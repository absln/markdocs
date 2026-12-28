//! 落盘：算出「整份重写」还是「只补改动区间」，然后真的写。
//!
//! Markdown 的改动几乎都落在文档中间的一小段，前后大段没动。整份 `fs::write`
//! 在 100 MB 级别要几十到几百毫秒，还白重写没变的字节。
//!
//! 但「只写改动区间」有个物理前提：区间之后的内容在文件里的偏移不能变，否则
//! 尾部得整段搬到新位置，搬的字节比整份写还多。所以只在两种情况走区间写：
//!
//! - 改动不改变总长度（等长替换：改错别字、换同长度词）；
//! - 改动一直延伸到文件末尾（接着写、末尾删改）。
//!
//! 中间插入/删除让尾部整体移位时，老老实实整份写。
//! 区间之外一个字节都不碰，所以调用方必须保证 `old` 就是磁盘上的内容。

use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

/// 旧内容小于这个长度就整份写：算前后缀反而更慢，小文件也不需要省这点 IO
const SPLICE_MIN: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WritePlan {
    /// 内容没变，不用动磁盘
    Nothing,
    /// 整份重写：首存、另存为、盘上内容和 `old` 对不上、改动让尾部移位
    Full,
    /// 从 `at` 起覆盖写新内容的 `[at, end_new)`，再把文件截到 `new_len`
    Splice { at: u64, end: u64, new_len: u64 },
}

pub fn plan(old: Option<&str>, new: &str) -> WritePlan {
    let Some(old) = old else {
        return WritePlan::Full;
    };
    if old == new {
        return WritePlan::Nothing;
    }
    if old.len() < SPLICE_MIN {
        return WritePlan::Full;
    }

    let shared_head = common_head(old, new);
    let shared_tail = common_tail(old, new, shared_head);
    let fresh = new.len() - shared_head - shared_tail;

    // 等长替换：尾部偏移不变，直接覆盖那一段
    let same_len = old.len() == new.len();
    // 改动吃到末尾：尾部没有要搬的东西，写完截断就好
    let reaches_end = shared_tail == 0;
    if !(same_len || reaches_end) || new.len() <= fresh * 3 {
        return WritePlan::Full;
    }
    WritePlan::Splice {
        at: shared_head as u64,
        end: (old.len() - shared_tail) as u64,
        new_len: new.len() as u64,
    }
}

/// 按计划写盘。返回实际用的计划（`Nothing` 表示磁盘已经是这个内容）。
pub fn write(path: &Path, old: Option<&str>, new: &str) -> std::io::Result<WritePlan> {
    let p = plan(old, new);
    match p {
        WritePlan::Nothing => {}
        WritePlan::Full => std::fs::write(path, new)?,
        WritePlan::Splice { at, end, new_len } => {
            let tail = old.map(|o| o.len() as u64 - end).unwrap_or(0) as usize;
            let head = at as usize;
            let stop = new.len() - tail;
            splice(path, at, &new.as_bytes()[head..stop], new_len)?;
        }
    }
    Ok(p)
}

/// 从 `at` 起覆盖写一段，再把文件截到 `new_len`。比写临时文件省一次全量拷贝，
/// 代价是写到一半崩了文件会是半新半旧——历史快照兜这件事。
fn splice(path: &Path, at: u64, mid: &[u8], new_len: u64) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().write(true).open(path)?;
    f.seek(SeekFrom::Start(at))?;
    f.write_all(mid)?;
    f.set_len(new_len)?;
    f.flush()
}

/// 公共前缀长度，落在 char 边界上
fn common_head(a: &str, b: &str) -> usize {
    let n = a.len().min(b.len());
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let mut i = 0;
    while i < n && ab[i] == bb[i] {
        i += 1;
    }
    while i > 0 && !(a.is_char_boundary(i) && b.is_char_boundary(i)) {
        i -= 1;
    }
    i
}

/// 公共后缀长度（不和前缀重叠），落在 char 边界上
fn common_tail(a: &str, b: &str, head: usize) -> usize {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let mut i = 0;
    let lim = a.len().min(b.len()) - head;
    while i < lim && ab[a.len() - 1 - i] == bb[b.len() - 1 - i] {
        i += 1;
    }
    while i > 0 && !(a.is_char_boundary(a.len() - i) && b.is_char_boundary(b.len() - i)) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn big(prefix: &str, body: &str, suffix: &str) -> String {
        format!("{prefix}{body}{suffix}")
    }

    #[test]
    fn small_docs_are_written_whole() {
        assert_eq!(plan(None, "abc"), WritePlan::Full);
        assert_eq!(plan(Some("abc"), "abc"), WritePlan::Nothing);
        assert_eq!(plan(Some("abc"), "abd"), WritePlan::Full);
    }

    #[test]
    fn same_length_edit_becomes_a_splice() {
        let head = "甲".repeat(100_000);
        let tail = "乙".repeat(100_000);
        let old = big(&head, "旧句子啊", &tail);
        let new = big(&head, "新句子呀", &tail);
        match plan(Some(&old), &new) {
            WritePlan::Splice { at, end, new_len } => {
                assert_eq!(at as usize, head.len());
                assert_eq!(end as usize, head.len() + "旧句子啊".len());
                assert_eq!(new_len as usize, new.len());
            }
            other => panic!("等长替换应当走区间写，实际 {other:?}"),
        }
    }

    #[test]
    fn growing_edit_in_the_middle_falls_back_to_full_write() {
        // 中间插一段：尾部在文件里的偏移全变，搬尾部比整份写还贵
        let head = "甲".repeat(100_000);
        let tail = "乙".repeat(100_000);
        let old = big(&head, "短", &tail);
        let new = big(&head, "中间插进来一大段", &tail);
        assert_eq!(plan(Some(&old), &new), WritePlan::Full);
    }

    #[test]
    fn scattered_edit_falls_back_to_full_write() {
        // 头尾都改：区间几乎覆盖全文，没必要绕路
        let old = format!("A{}B", "x".repeat(300_000));
        let new = format!("C{}D", "x".repeat(300_000));
        assert_eq!(plan(Some(&old), &new), WritePlan::Full);
    }

    #[test]
    fn append_only_edit_writes_the_new_tail() {
        let old = "x".repeat(300_000);
        let new = format!("{old}追加的一段");
        match plan(Some(&old), &new) {
            WritePlan::Splice { at, end, new_len } => {
                assert_eq!(at as usize, old.len());
                assert_eq!(end as usize, old.len());
                assert_eq!(new_len as usize, new.len());
            }
            other => panic!("应当只补尾巴，实际 {other:?}"),
        }
    }

    #[test]
    fn splice_never_cuts_a_char_in_half() {
        let head = "中".repeat(90_000); // 每个字 3 字节
        let old = format!("{head}甲尾");
        let new = format!("{head}乙尾");
        let WritePlan::Splice { at, .. } = plan(Some(&old), &new) else {
            panic!("应当是区间写")
        };
        assert!(new.is_char_boundary(at as usize));
        assert!(old.is_char_boundary(at as usize));
    }

    #[test]
    fn write_leaves_the_file_exactly_as_the_new_text() {
        let dir = std::env::temp_dir().join(format!("markdocs-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("doc.md");

        let head = "前".repeat(80_000);
        let tail = "后".repeat(80_000);
        let old = format!("{head}一{tail}");
        std::fs::write(&p, &old).unwrap();

        // 中部等长替换
        let mid = format!("{head}丁{tail}");
        assert!(matches!(
            write(&p, Some(&old), &mid).unwrap(),
            WritePlan::Splice { .. }
        ));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), mid);

        // 追加
        let longer = format!("{mid}再见");
        write(&p, Some(&mid), &longer).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), longer);

        // 末尾删一截
        let shorter = format!("{head}丁{}", &tail[..tail.len() - 3]);
        write(&p, Some(&longer), &shorter).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), shorter);

        // 中间插入：允许整份写，但内容必须对
        let inserted = format!("{head}丁{tail}插一段");
        write(&p, Some(&shorter), &inserted).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), inserted);

        // 内容一样就不动盘
        assert_eq!(
            write(&p, Some(&shorter), &shorter).unwrap(),
            WritePlan::Nothing
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
