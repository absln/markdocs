//! 保存历史：每次落盘留一份快照，按文档存 `%APPDATA%\MarkDocs\history\<hash>\`。
//!
//! 和 `drafts.rs` 同一个理由：笔记目录只该有 `.md`。文件名是秒级时间戳，
//! 按名字倒序读出来就是「新到旧」。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

// 自动保存 1.5 秒一次，若「每次保存留一份、共 40 份」则几分钟就把历史刷光。
// 改成分级保留：最近 10 份逐份留、2 小时内每 5 分钟留 1 份、30 天内每天留 1 份。
const KEEP_RECENT: usize = 10;
const FINE_BUCKET: u64 = 300;
const FINE_WINDOW: u64 = 2 * 3600;
const COARSE_BUCKET: u64 = 86400;
const COARSE_WINDOW: u64 = 30 * 86400;
const KEEP_MAX: usize = 64;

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
///
/// 「相同」先查进程内哈希：几十 MB 的文档每次保存都整读上一份来比，
/// 比写盘本身还慢。
pub(crate) fn snapshot(doc: &Path, md: &str) -> Option<PathBuf> {
    let d = dir()?.join(key_of(doc));
    std::fs::create_dir_all(&d).ok()?;
    let h = hash(md);
    let mut seen = seen().lock().ok()?;
    if seen.get(doc) == Some(&h) {
        return None;
    }
    if let Some(last) = list(doc).first() {
        if std::fs::read_to_string(&last.path).is_ok_and(|s| s == md) {
            seen.insert(doc.to_path_buf(), h);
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
    seen.insert(doc.to_path_buf(), h);
    prune(&d);
    Some(path)
}

/// 上次留快照时的内容哈希（进程内）
static SEEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, u64>>> =
    std::sync::OnceLock::new();

fn seen() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, u64>> {
    SEEN.get_or_init(Default::default)
}

fn hash(md: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in md.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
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
    let mut all: Vec<(u64, u32, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("md") {
                return None;
            }
            let stem = p.file_stem()?.to_str()?;
            let (at, seq) = match stem.split_once('-') {
                Some((t, s)) => (t.parse::<u64>().ok()?, s.parse::<u32>().ok()?),
                None => (stem.parse::<u64>().ok()?, 0),
            };
            Some((at, seq, p))
        })
        .collect();
    if all.len() <= KEEP_RECENT {
        return;
    }
    // 新到旧：每个时间桶只留最新的一份，越近越细
    all.sort_by_key(|(at, seq, _)| (std::cmp::Reverse(*at), std::cmp::Reverse(*seq)));
    let now = now_secs();
    let mut fine_seen = Vec::new();
    let mut coarse_seen = Vec::new();
    let mut keep: Vec<PathBuf> = Vec::new();
    for (i, (at, _, path)) in all.iter().enumerate() {
        let age = now.saturating_sub(*at);
        let retain = if i < KEEP_RECENT {
            // 最近几份也要占住自己的桶，否则后面的快照会在同一时间桶里再留一份
            fine_seen.push(*at / FINE_BUCKET);
            coarse_seen.push(*at / COARSE_BUCKET);
            true
        } else if age <= FINE_WINDOW {
            let bucket = *at / FINE_BUCKET;
            if !fine_seen.contains(&bucket) {
                fine_seen.push(bucket);
                true
            } else {
                false
            }
        } else if age <= COARSE_WINDOW {
            let bucket = *at / COARSE_BUCKET;
            if !coarse_seen.contains(&bucket) {
                coarse_seen.push(bucket);
                true
            } else {
                false
            }
        } else {
            false
        };
        if retain && keep.len() < KEEP_MAX {
            keep.push(path.clone());
        }
    }
    for (_, _, path) in all {
        if !keep.contains(&path) {
            let _ = std::fs::remove_file(path);
        }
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
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn test_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("markdocs-history-{}-{tag}", std::process::id()))
    }

    fn restore_env(saved: Option<std::ffi::OsString>) {
        match saved {
            Some(v) => unsafe { std::env::set_var("MARKDOCS_HISTORY_DIR", v) },
            None => unsafe { std::env::remove_var("MARKDOCS_HISTORY_DIR") },
        }
    }

    #[test]
    fn snapshot_dedupes_and_lists_newest_first() {
        let _g = env_lock();
        let saved = std::env::var_os("MARKDOCS_HISTORY_DIR");
        let d = test_dir("dedupe");
        let _ = std::fs::remove_dir_all(&d);
        // SAFETY: ENV_LOCK 串行化本模块测试，只影响本进程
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

        restore_env(saved);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn prune_keeps_fine_recent_and_coarse_old() {
        let _g = env_lock();
        let saved = std::env::var_os("MARKDOCS_HISTORY_DIR");
        let d = test_dir("prune");
        let _ = std::fs::remove_dir_all(&d);
        // SAFETY: ENV_LOCK 串行化本模块测试，只影响本进程
        unsafe { std::env::set_var("MARKDOCS_HISTORY_DIR", &d) };
        let doc = Path::new("D:/book/old.md");
        let sub = d.join(key_of(doc));
        std::fs::create_dir_all(&sub).unwrap();

        let now = now_secs();
        let mut ats = Vec::new();
        for i in 0..20 {
            ats.push(now - i * 30); // 最近 10 分钟：每 30 秒一份
        }
        for i in 0..20 {
            ats.push(now - 600 - i * 600); // 2~3.5 小时前：每 10 分钟一份
        }
        for day in 1..=35 {
            ats.push(now - day * 86400); // 每天一份，跨 35 天
        }
        for at in &ats {
            std::fs::write(sub.join(format!("{at:010}.md")), "x").unwrap();
        }
        prune(&sub);

        let left = list(doc);
        assert!(left.len() <= KEEP_MAX);
        assert!(left.len() >= 30, "30 天内的每日快照应保留下来");
        for at in &ats[..KEEP_RECENT] {
            assert!(
                left.iter().any(|s| s.at == *at),
                "最近 {KEEP_RECENT} 份应逐份保留"
            );
        }
        assert!(
            !left.iter().any(|s| s.at <= now - 31 * 86400),
            "超出保留窗口的老快照应裁掉"
        );
        // 2 小时内原有 31 份：最近 10 份逐份留，其余按 5 分钟桶去抖
        let fine = left.iter().filter(|s| s.at > now - FINE_WINDOW).count();
        assert!(fine <= 22, "2 小时内按 5 分钟桶去抖，实际 {fine}");

        restore_env(saved);
        let _ = std::fs::remove_dir_all(&d);
    }
}
