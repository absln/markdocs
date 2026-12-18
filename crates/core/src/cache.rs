//! 解析结果缓存：同一个文件第二次打开时跳过 `parse_document`。
//!
//! 为什么值得做：百万字符的文档打开 25 ms，其中约一半是「按行切 + 行内扫描」。
//! 块树（`Vec<Block>`）一旦解析出来就是纯数据，命中缓存只要一次 clone，
//! 比重新扫一遍字符串快得多——尤其是多标签来回切换、最近打开列表反复点同一份文件。
//!
//! 失效条件是**文件身份 + 大小 + mtime**：三者任一变化就重解析。不做内容哈希，
//! 因为算全量哈希本身的代价和解析差不多；mtime 精度到毫秒，编辑保存后必然变化。
//!
//! 缓存只在**当前进程内**有效（不做磁盘序列化）：块树字段多，落盘格式的维护成本
//! 比它省下的时间贵，而且进程重启后系统文件缓存已经热了，冷启动并不是瓶颈。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::model::Block;

/// 一个文件的身份：路径 + 字节数 + 修改时间（毫秒）
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct FileKey {
    pub path: PathBuf,
    pub len: u64,
    pub mtime_ms: u128,
}

impl FileKey {
    /// 从磁盘上读身份；读不到（比如还没保存过的新文档）就返回 None，不缓存
    pub fn of(path: &Path) -> Option<FileKey> {
        let meta = std::fs::metadata(path).ok()?;
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        Some(FileKey {
            path: path.to_path_buf(),
            len: meta.len(),
            mtime_ms,
        })
    }
}

/// 有上限的 LRU：容量按「文件个数」算，超过就丢最久没用的那份
pub struct ParseCache {
    map: HashMap<FileKey, Vec<Block>>,
    /// 使用顺序：末尾是最近用过的
    order: Vec<FileKey>,
    cap: usize,
    hits: u64,
    misses: u64,
}

impl ParseCache {
    pub fn new(cap: usize) -> Self {
        ParseCache {
            map: HashMap::new(),
            order: Vec::new(),
            cap: cap.max(1),
            hits: 0,
            misses: 0,
        }
    }

    pub fn get(&mut self, key: &FileKey) -> Option<Vec<Block>> {
        let blocks = self.map.get(key).cloned();
        match blocks {
            Some(b) => {
                self.hits += 1;
                self.touch(key);
                Some(b)
            }
            None => {
                self.misses += 1;
                None
            }
        }
    }

    pub fn put(&mut self, key: FileKey, blocks: Vec<Block>) {
        if self.map.insert(key.clone(), blocks).is_none() {
            // 新条目才会把容量撑大
            self.order.retain(|k| k != &key);
            self.order.push(key.clone());
        } else {
            self.touch(&key);
        }
        while self.order.len() > self.cap {
            let old = self.order.remove(0);
            self.map.remove(&old);
        }
    }

    fn touch(&mut self, key: &FileKey) {
        self.order.retain(|k| k != key);
        self.order.push(key.clone());
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// (命中, 未命中) 计数，`bench` 用它确认缓存真的生效
    pub fn stats(&self) -> (u64, u64) {
        (self.hits, self.misses)
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

impl Default for ParseCache {
    fn default() -> Self {
        // 8 份：够覆盖「几个标签 + 最近打开里的前几条」，内存上百万字符约 3 MB/份
        ParseCache::new(8)
    }
}

static GLOBAL: OnceLock<Mutex<ParseCache>> = OnceLock::new();

/// 进程级缓存。单独拿出来而不是挂在 `Editor` 上：换标签、重开文件都会新建
/// `Editor`，缓存必须活得比它们久。
pub fn global() -> &'static Mutex<ParseCache> {
    GLOBAL.get_or_init(|| Mutex::new(ParseCache::default()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BlockKind;

    fn key(n: u8) -> FileKey {
        FileKey {
            path: PathBuf::from(format!("{n}.md")),
            len: n as u64,
            mtime_ms: n as u128,
        }
    }

    #[test]
    fn lru_hits_and_evicts_oldest() {
        let mut c = ParseCache::new(2);
        c.put(key(1), vec![Block::new(1, BlockKind::Paragraph, "a")]);
        c.put(key(2), vec![Block::new(2, BlockKind::Paragraph, "b")]);
        assert!(c.get(&key(1)).is_some(), "刚放进去要能命中");
        // 再放第三份：最久没用的应该换成 2（1 刚被访问过）
        c.put(key(3), vec![Block::new(3, BlockKind::Paragraph, "c")]);
        assert!(c.get(&key(1)).is_some());
        assert!(c.get(&key(2)).is_none(), "最久没用的被淘汰");
        assert_eq!(c.len(), 2);
        let (hits, misses) = c.stats();
        assert_eq!(hits, 2);
        assert_eq!(misses, 1);
    }

    #[test]
    fn key_tracks_file_identity() {
        let dir = std::env::temp_dir().join(format!("markdocs-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.md");
        std::fs::write(&f, "# a\n").unwrap();
        let k1 = FileKey::of(&f).expect("文件在，应该能取到身份");
        // 内容变了、长度也变了 → key 必须不同，否则会拿到旧块树
        std::fs::write(&f, "# a\n\n更多内容\n").unwrap();
        let k2 = FileKey::of(&f).unwrap();
        assert_ne!(k1, k2);
        // 不存在的文件不缓存
        assert!(FileKey::of(&dir.join("nope.md")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
