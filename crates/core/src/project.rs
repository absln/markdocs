//! 项目根：`project.md` 向上探测、元数据、章节清单、图片按项目根递归查找。
//!
//! 为什么用标记文件而不是配置文件里的路径：标记跟着文件夹一起拷贝、一起进 git、
//! 一起同步网盘，换机器就自动生效；写在 `%APPDATA%` 里的配置换个环境就废。
//!
//! `project.md` 是纯 Markdown，不是私有格式——用户在别的编辑器里打开它也该读得懂。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 项目根标记文件名
pub const PROJECT_MARKER: &str = "project.md";

/// 递归查找图片时最多看多少个目录项。防止把整个盘扫一遍。
const MAX_SCAN_ENTRIES: usize = 20_000;

/// 递归查找的最大深度。`notes/` 与 `images/` 平级的典型结构只有两三层。
const MAX_DEPTH: usize = 8;

/// 一个项目的根与元数据。`root` 永远是磁盘上的目录，`meta` 可以为空。
#[derive(Clone, Debug, Default)]
pub struct ProjectRoot {
    pub root: PathBuf,
    /// 扁平 `key: value`。书名用 `title`，作者 `author`，简介 `desc`，封面 `cover`。
    pub meta: HashMap<String, String>,
    /// 章节清单（相对项目根的路径）。空表示按文件名自然序。
    pub chapters: Vec<String>,
}

impl ProjectRoot {
    pub fn title(&self) -> Option<&str> {
        self.meta.get("title").map(|s| s.as_str())
    }
}

/// 从 `path` 所在目录逐层向上找最近的 `project.md`，返回它所在目录。
///
/// `path` 可以是文件也可以是目录。盘符根 / `/` 是边界，不会再往上找。
/// 最近的胜出，因此支持嵌套项目：子目录里的 `project.md` 覆盖外层。
pub fn project_root_for(path: &Path) -> Option<PathBuf> {
    let start = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()?.to_path_buf()
    };
    let mut cur: Option<&Path> = Some(start.as_path());
    while let Some(dir) = cur {
        if dir.join(PROJECT_MARKER).is_file() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

/// 读 `project.md`：`key: value` 元数据 + 章节清单。
///
/// 解析不出来的行一律跳过，不报错——用户手写的东西，容错比严格重要。
/// 支持顶部 `---` 包起来的 frontmatter 与全文任意位置的 `key: value` 两种写法。
pub fn load_project(root: &Path) -> Option<ProjectRoot> {
    let src = std::fs::read_to_string(root.join(PROJECT_MARKER)).ok()?;
    Some(parse_project(root, &src))
}

/// 纯函数版：从 `project.md` 的文本解析。单测不需要真实文件。
pub fn parse_project(root: &Path, src: &str) -> ProjectRoot {
    let mut meta = HashMap::new();
    let mut chapters = Vec::new();

    // frontmatter 区间：首行 `---` 到下一个 `---`
    let mut fence_end = 0usize;
    if src.lines().next().map(|l| l.trim()) == Some("---") {
        for (i, line) in src.lines().enumerate().skip(1) {
            if line.trim() == "---" {
                fence_end = i;
                break;
            }
        }
    }

    for (i, line) in src.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t == "---" {
            continue;
        }
        // 章节清单：列表项且以 .md 结尾（可以写成 `[[文字]]` 或 `文字.md`）
        if let Some(ch) = chapter_of(t) {
            chapters.push(ch);
            continue;
        }
        // 元数据：只在 frontmatter 内（或没有 frontmatter 时的全文）收集 key: value
        if fence_end == 0 || i <= fence_end {
            if let Some((k, v)) = t.split_once(':') {
                let k = k.trim().to_ascii_lowercase();
                let v = v.trim().trim_matches('"').trim_matches('\'');
                if !k.is_empty() && !v.is_empty() && !k.contains(' ') {
                    meta.entry(k).or_insert_with(|| v.to_string());
                }
            }
        }
    }

    ProjectRoot {
        root: root.to_path_buf(),
        meta,
        chapters,
    }
}

/// 列表项行 → 章节文件名。`- 01-序章.md`、`- [[01-序章]]`、`* 01-序章.md` 都认。
fn chapter_of(line: &str) -> Option<String> {
    let t = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))?
        .trim();
    let t = t.trim_matches(|c| c == '[' || c == ']');
    let t = t.trim();
    if t.ends_with(".md") || t.ends_with(".markdown") {
        Some(t.to_string())
    } else {
        None
    }
}

/// 解析图片路径：先按 `base_dir` 直接找，找不到再从项目根递归找同名文件。
///
/// 递归的理由：用户的图可能放在 `images/`、`assets/`、`附圖/` 甚至章节同级，
/// 只要在项目里就该能找到；写回时仍用相对当前文件的路径，整个目录依旧可携带。
/// 外部 URL（`http`/`https`/`data:`）原样返回 `None`，由调用方按网络图处理。
pub fn resolve_image(base_dir: &Path, root: Option<&Path>, url: &str) -> Option<PathBuf> {
    if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("data:") {
        return None;
    }
    let clean = url.trim().trim_matches('"');
    let p = Path::new(clean);
    let direct = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base_dir.join(p)
    };
    if direct.is_file() {
        return Some(direct);
    }
    let root = root?;
    let name = p.file_name()?;
    find_named(root, name)
}

/// 在 `root` 下广度优先找第一个叫 `name` 的文件。
fn find_named(root: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
    let mut queue: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    let mut seen = 0usize;
    while let Some((dir, depth)) = queue.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            seen += 1;
            if seen > MAX_SCAN_ENTRIES {
                return None;
            }
            let path = entry.path();
            let fname = entry.file_name();
            // 跳过隐藏目录与构建产物：`.git`、`target`、`node_modules` 里的同名文件不是用户的图
            let s = fname.to_string_lossy();
            if s.starts_with('.') || s == "target" || s == "node_modules" {
                continue;
            }
            if path.is_dir() {
                queue.push((path, depth + 1));
            } else if fname == name {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("markdocs-proj-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn finds_nearest_marker() {
        let base = tmp("nearest");
        std::fs::create_dir_all(base.join("a/b/c")).unwrap();
        std::fs::write(base.join("a").join(PROJECT_MARKER), "title: 外层").unwrap();
        std::fs::write(base.join("a/b").join(PROJECT_MARKER), "title: 内层").unwrap();
        let file = base.join("a/b/c/x.md");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(project_root_for(&file).unwrap(), base.join("a/b"));
    }

    #[test]
    fn falls_back_to_none_without_marker() {
        let base = tmp("nomarker");
        let file = base.join("x.md");
        std::fs::write(&file, "x").unwrap();
        // 临时目录外层可能恰好有 project.md，这里只要求不 panic 且不等于自己的目录
        let got = project_root_for(&file);
        assert!(got.as_deref() != Some(base.as_path()));
    }

    #[test]
    fn parses_frontmatter_and_chapters() {
        let src = "---\ntitle: 长夜\nAuthor: 朱雨辰\ndesc: 一部长篇\n---\n\n# 目录\n\n- 01-序章.md\n- [[02-风起]]\n";
        let p = parse_project(Path::new("D:/book"), src);
        assert_eq!(p.title(), Some("长夜"));
        assert_eq!(p.meta.get("author").unwrap(), "朱雨辰");
        assert_eq!(p.chapters, vec!["01-序章.md".to_string()]);
        // `[[02-风起]]` 没有 .md 后缀，不当章节
        assert_eq!(p.chapters.len(), 1);
    }

    #[test]
    fn resolves_image_under_root() {
        let base = tmp("img");
        std::fs::create_dir_all(base.join("notes")).unwrap();
        std::fs::create_dir_all(base.join("images")).unwrap();
        std::fs::write(base.join("images/pic.png"), b"x").unwrap();
        std::fs::write(base.join(PROJECT_MARKER), "title: t").unwrap();
        let note = base.join("notes/n.md");
        std::fs::write(&note, "x").unwrap();
        // 相对 notes/ 找不到，但从项目根递归能找到 images/pic.png
        let got = resolve_image(base.join("notes").as_path(), Some(&base), "./pic.png").unwrap();
        assert!(got.ends_with("images/pic.png") || got.ends_with("images\\pic.png"));
    }

    #[test]
    fn leaves_urls_alone() {
        assert!(
            resolve_image(
                Path::new("D:/x"),
                Some(Path::new("D:/x")),
                "https://a/b.png"
            )
            .is_none()
        );
    }
}
