//! 项目导航：以 `project.md` 所在目录为根的文件树（只列 Markdown 文件与含文件的目录）。
//!
//! 为什么和「篇内大纲」分开：大纲是当前文档的标题结构，跟着光标走；
//! 导航是整本书有哪些章、在哪些子目录里，跟着项目根走。
//!
//! 扫描结果缓存在 `MarkDocs::nav_nodes`，只在打开/保存/切换项目时重建——
//! 渲染路径不做磁盘遍历。

use std::path::{Path, PathBuf};

use markdocs_core::project::PROJECT_MARKER;

/// 左侧导航栏宽度（逻辑像素）
pub(crate) const NAV_W: f32 = 220.0;
const MAX_ENTRIES: usize = 500;
const MAX_DEPTH: usize = 8;

/// 导航树里的一行
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NavEntry {
    /// 显示名（文件名或目录名）
    pub(crate) name: String,
    /// 相对项目根的路径（目录以 `/` 结尾，仅用于展示/单测稳定）
    pub(crate) rel: String,
    pub(crate) path: PathBuf,
    /// 0 = 项目根下的直接子项
    pub(crate) depth: usize,
    pub(crate) is_dir: bool,
}

/// 扫描项目根下的 Markdown 与子目录，深度优先、目录在前、同类按名字排序。
///
/// - 跳过隐藏目录、`target`、`node_modules`；
/// - 不含任何 Markdown 的目录不显示（不摆空壳目录）；
/// - `project.md` 自己是项目标记，不列进章节树。
pub(crate) fn scan(root: &Path) -> Vec<NavEntry> {
    let mut out = Vec::new();
    walk(root, 0, root, &mut out);
    out
}

fn walk(dir: &Path, depth: usize, root: &Path, out: &mut Vec<NavEntry>) -> bool {
    if depth > MAX_DEPTH || out.len() >= MAX_ENTRIES {
        return false;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            dirs.push(p);
        } else {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let lower = name.to_lowercase();
            if lower.ends_with(".md") || lower.ends_with(".markdown") {
                if name.eq_ignore_ascii_case(PROJECT_MARKER) {
                    continue;
                }
                files.push(p);
            }
        }
    }
    let sort_key = |p: &PathBuf| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    dirs.sort_by_key(sort_key);
    files.sort_by_key(sort_key);

    let mut any = false;
    for d in dirs {
        if out.len() >= MAX_ENTRIES {
            break;
        }
        let mark = out.len();
        let name = d
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        out.push(NavEntry {
            name,
            rel: rel_of(root, &d, true),
            path: d.clone(),
            depth,
            is_dir: true,
        });
        let before = out.len();
        if walk(&d, depth + 1, root, out) && out.len() > before {
            any = true;
        } else {
            // 空目录（或只有非 md）：把刚占位的目录行撤掉
            out.truncate(mark);
        }
    }
    for f in files {
        if out.len() >= MAX_ENTRIES {
            break;
        }
        let name = f
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        out.push(NavEntry {
            name,
            rel: rel_of(root, &f, false),
            path: f,
            depth,
            is_dir: false,
        });
        any = true;
    }
    any
}

fn rel_of(root: &Path, p: &Path, is_dir: bool) -> String {
    let rel = p
        .strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/");
    if is_dir {
        format!("{rel}/")
    } else {
        rel
    }
}

/// 项目显示名：`project.md` 的 `title`，否则目录名
pub(crate) fn project_title(root: &Path) -> String {
    if let Some(pr) = markdocs_core::project::load_project(root) {
        if let Some(t) = pr.title() {
            if !t.trim().is_empty() {
                return t.trim().to_string();
            }
        }
    }
    root.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "项目".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("markdocs-nav-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn scan_lists_dirs_first_and_skips_non_markdown() {
        let d = tmpdir("scan");
        std::fs::create_dir_all(d.join("chapters/part1")).unwrap();
        std::fs::create_dir_all(d.join("empty")).unwrap();
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::write(d.join("project.md"), "title: 测试书").unwrap();
        std::fs::write(d.join("preface.md"), "# 前言").unwrap();
        std::fs::write(d.join("notes.txt"), "x").unwrap();
        std::fs::write(d.join("chapters/01.md"), "# 一").unwrap();
        std::fs::write(d.join("chapters/part1/deep.md"), "# 深").unwrap();
        std::fs::write(d.join("empty/readme.txt"), "x").unwrap();
        std::fs::write(d.join(".git/x.md"), "# 隐藏").unwrap();

        let list = scan(&d);
        let rels: Vec<&str> = list.iter().map(|e| e.rel.as_str()).collect();
        assert_eq!(
            rels,
            vec![
                "chapters/",
                "chapters/part1/",
                "chapters/part1/deep.md",
                "chapters/01.md",
                "preface.md"
            ],
            "目录在前、空目录/隐藏目录/非 md/项目标记都不出现：{rels:?}"
        );
        assert!(list[0].is_dir && list[3].depth == 1 && list[3].path.ends_with("01.md"));
        assert_eq!(project_title(&d), "测试书");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn scan_handles_missing_root() {
        let bogus = std::env::temp_dir().join("markdocs-nav-does-not-exist-xyz");
        assert!(scan(&bogus).is_empty());
        assert_eq!(project_title(&bogus), "markdocs-nav-does-not-exist-xyz");
    }
}
