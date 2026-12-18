//! 崩溃草稿：脏内容按路径哈希写 `%APPDATA%\MarkDocs\drafts\`，保存成功即删。
//!
//! 为什么不在笔记目录里存：用户目录只该有 `.md`，出现隐藏文件会让 git、网盘、
//! 别的编辑器的「全目录扫描」多出垃圾。草稿是应用自己的状态，放应用数据目录。
//!
//! 一对文件：`<hash>.md` 是内容，`<hash>.path` 是原路径（恢复时需要知道往哪放回）。

use std::path::{Path, PathBuf};

pub(crate) fn drafts_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MARKDOCS_DRAFTS_DIR") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))?;
    Some(base.join("MarkDocs").join("drafts"))
}

fn key_of(path: &Path) -> String {
    let s = path.to_string_lossy().to_lowercase();
    format!("{:016x}", markdocs_core::index::fnv1a(s.as_bytes()))
}

/// 写一份草稿（覆盖旧的）。失败静默：草稿是尽力而为，不能因为它影响保存。
pub(crate) fn put(path: &Path, md: &str) {
    let Some(dir) = drafts_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let k = key_of(path);
    let _ = std::fs::write(dir.join(format!("{k}.md")), md);
    let _ = std::fs::write(
        dir.join(format!("{k}.path")),
        path.to_string_lossy().as_bytes(),
    );
}

/// 保存成功后清掉这一份。
pub(crate) fn clear(path: &Path) {
    let Some(dir) = drafts_dir() else {
        return;
    };
    let k = key_of(path);
    let _ = std::fs::remove_file(dir.join(format!("{k}.md")));
    let _ = std::fs::remove_file(dir.join(format!("{k}.path")));
}

/// 启动时列出所有草稿：(原路径, 内容)。读不出来的条目直接跳过并清理。
pub(crate) fn list() -> Vec<(PathBuf, String)> {
    let Some(dir) = drafts_dir() else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let side = p.with_extension("path");
        let Ok(orig) = std::fs::read_to_string(&side) else {
            // 没有侧车文件说明写了一半就崩了，无从恢复
            let _ = std::fs::remove_file(&p);
            continue;
        };
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        out.push((PathBuf::from(orig.trim()), text));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_list_clear() {
        let dir = std::env::temp_dir().join(format!("markdocs-drafts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // SAFETY: 单线程测试，指到临时目录不影响其他线程
        unsafe { std::env::set_var("MARKDOCS_DRAFTS_DIR", &dir) };
        let orig = PathBuf::from("D:/book/a.md");
        put(&orig, "# 草稿内容\n");
        let all = list();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].1, "# 草稿内容\n");
        clear(&orig);
        assert!(list().is_empty());
        unsafe { std::env::remove_var("MARKDOCS_DRAFTS_DIR") };
        let _ = std::fs::remove_dir_all(&dir);
    }
}
