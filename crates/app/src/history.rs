//! 保存历史：每次落盘留一份快照，按文档存 `%APPDATA%\MarkDocs\history\<hash>\`。
//!
//! 和 `drafts.rs` 同一个理由：笔记目录只该有 `.md`。文件名是秒级时间戳，
//! 按名字倒序读出来就是「新到旧」。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const KEEP: usize = 40;

pub(crate) fn dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MARKDOCS_HISTORY_DIR") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))?;
    Some(base.join("MarkDocs").join("history"))
}

fn key_of(path: &Path) -> String {
    let s = path.to_string_lossy().to_lowercase();
    format!("{:016x}", markdocs_core::index::fnv1a(s.as_bytes()))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) struct Snapshot {
    pub at: u64,
    /// 同一秒内的第几份（文件名后缀），用于排序
    seq: u32,
    pub path: PathBuf,
}

/// 留一份快照。内容和最新一份相同就不写；失败静默——历史不能影响保存本身。
pub(crate) fn snapshot(doc: &Path, md: &str) -> Option<PathBuf> {
    let d = dir()?.join(key_of(doc));
    std::fs::create_dir_all(&d).ok()?;
    if let Some(last) = list(doc).first() {
        if std::fs::read_to_string(&last.path).is_ok_and(|s| s == md) {
            return None;
        }
    }
    let at = now_secs();
    let mut path = d.join(format!("{at:010}.md"));
    let mut n = 1;
    // 同一秒内两次不同内容（保存后立刻又改）时加后缀，不覆盖刚写完的那份
    while path.exists() {
        path = d.join(format!("{at:010}-{n}.md"));
        n += 1;
    }
    std::fs::write(&path, md).ok()?;
    prune(&d);
    Some(path)
}

/// 某文档的快照，新到旧。
pub(crate) fn list(doc: &Path) -> Vec<Snapshot> {
    let Some(d) = dir().map(|b| b.join(key_of(doc))) else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(&d) else {
        return Vec::new();
    };
    let mut out: Vec<Snapshot> = rd
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("md"))
        .filter_map(|e| {
            let path = e.path();
            let stem = path.file_stem()?.to_str()?;
            let (at, seq) = match stem.split_once('-') {
                Some((t, s)) => (t.parse::<u64>().ok()?, s.parse::<u32>().ok()?),
                None => (stem.parse::<u64>().ok()?, 0),
            };
            Some(Snapshot { at, seq, path })
        })
        .collect();
    out.sort_by_key(|s| (std::cmp::Reverse(s.at), std::cmp::Reverse(s.seq)));
    out
}

pub(crate) fn load(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}

fn prune(d: &Path) {
    let Ok(rd) = std::fs::read_dir(d) else {
        return;
    };
    let mut all: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("md"))
        .collect();
    if all.len() <= KEEP {
        return;
    }
    all.sort();
    for p in &all[..all.len() - KEEP] {
        let _ = std::fs::remove_file(p);
    }
}

/// 相对时间：历史列表里给「几分钟前」比给绝对时间更能说明新旧。
pub(crate) fn ago(at: u64) -> String {
    let d = now_secs().saturating_sub(at);
    match d {
        0..=59 => "刚刚".to_string(),
        60..=3599 => format!("{} 分钟前", d / 60),
        3600..=86399 => format!("{} 小时前", d / 3600),
        _ => format!("{} 天前", d / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_dedupes_and_lists_newest_first() {
        let d = std::env::temp_dir().join(format!("markdocs-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        // SAFETY: 单线程测试，只影响本进程
        unsafe { std::env::set_var("MARKDOCS_HISTORY_DIR", &d) };
        let doc = Path::new("D:/book/a.md");

        assert!(snapshot(doc, "# 一\n").is_some());
        assert!(snapshot(doc, "# 一\n").is_none(), "同一内容不重复留档");
        assert!(snapshot(doc, "# 二\n").is_some());

        let all = list(doc);
        assert_eq!(all.len(), 2);
        assert_eq!(load(&all[0].path).as_deref(), Some("# 二\n"));
        assert_eq!(load(&all[1].path).as_deref(), Some("# 一\n"));
        assert!(ago(all[0].at).ends_with('前') || ago(all[0].at) == "刚刚");

        unsafe { std::env::remove_var("MARKDOCS_HISTORY_DIR") };
        let _ = std::fs::remove_dir_all(&d);
    }
}
