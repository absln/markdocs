//! 未引用图片的回收：扫项目里的 `.md`，比对磁盘上的图片文件，找出没人引用的那些。
//!
//! 只负责「算」和「账本」，删除动作由调用方执行（移到 `.trash/` 并记一笔）。
//! 账本 `.trash/index.tsv` 是纯文本，一行一条：
//! `b\t<批次时间>` 起一批，随后 `f\t<移到哪>\t<原来在哪>`，撤销时按批次回放。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const IMG_EXT: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif"];
const SKIP_DIRS: [&str; 6] = [
    ".git",
    ".trash",
    "target",
    "node_modules",
    ".obsidian",
    "dist",
];

pub fn is_image(p: &Path) -> bool {
    p.extension()
        .map(|e| IMG_EXT.contains(&e.to_string_lossy().to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// 从一段 Markdown（含 HTML `<img>`）里抠出图片目标，原样返回（不做相对路径解析）
pub fn image_refs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'!' && i + 1 < b.len() && b[i + 1] == b'[' {
            if let Some((_alt, next)) = bracket_body(text, i + 1) {
                if let Some(dest) = paren_dest(text, next) {
                    out.push(dest);
                }
                i = next;
                continue;
            }
        }
        if b[i..].starts_with(b"<img") || b[i..].starts_with(b"<IMG") {
            if let Some(rest) = text.get(i..) {
                if let Some(end) = rest.find('>') {
                    let tag = &rest[..end];
                    if let Some(src) = attr(tag, "src") {
                        out.push(src);
                    }
                    i += end;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// `[..]` 的正文之后的位置（`[` 的下标传入）
fn bracket_body(text: &str, open: usize) -> Option<(&str, usize)> {
    let b = text.as_bytes();
    let mut depth = 0usize;
    for i in open..b.len() {
        match b[i] {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&text[open + 1..i], i + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// `(..)` 里的目标：`<a b.png>` 取尖括号内，否则取到空白为止（丢掉 `"title"`）
fn paren_dest(text: &str, at: usize) -> Option<String> {
    let rest = text.get(at..)?;
    let rest = rest.strip_prefix('(')?;
    let end = rest.find(')')?;
    let inner = rest[..end].trim();
    let dest = if let Some(t) = inner.strip_prefix('<') {
        t.split('>').next().unwrap_or("").trim()
    } else {
        inner.split_whitespace().next().unwrap_or("")
    };
    Some(dest.to_string())
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&format!("{name}="))?;
    let rest = &tag[at + name.len() + 1..];
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let body = &rest[1..];
        return Some(body.split(quote).next()?.to_string());
    }
    Some(rest.split_whitespace().next()?.to_string())
}

/// 项目里所有图片（相对 root，`/` 分隔小写）与所有被引用的图片
pub struct Scan {
    pub images: Vec<PathBuf>,
    pub refs: BTreeSet<String>,
}

pub fn scan(root: &Path) -> Scan {
    let mut images = Vec::new();
    let mut refs = BTreeSet::new();
    walk(root, root, &mut images, &mut refs);
    images.sort();
    Scan { images, refs }
}

fn walk(root: &Path, dir: &Path, images: &mut Vec<PathBuf>, refs: &mut BTreeSet<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if p.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                walk(root, &p, images, refs);
            }
            continue;
        }
        if is_image(&p) {
            if let Some(k) = rel_key(root, &p) {
                images.push(p.clone());
                let _ = k;
            }
            continue;
        }
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "md" && ext != "markdown" {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        let base = p.parent().unwrap_or(root);
        for href in image_refs(&text) {
            if href.starts_with("http://")
                || href.starts_with("https://")
                || href.starts_with("data:")
            {
                continue;
            }
            let href = href.split('#').next().unwrap_or("").trim();
            if href.is_empty() {
                continue;
            }
            let abs = base.join(href.replace('/', std::path::MAIN_SEPARATOR_STR));
            if let Some(k) = rel_key(root, &abs) {
                refs.insert(k);
            }
        }
    }
}

/// 统一口径：绝对路径 → 相对 root、`/` 分隔、小写。存在性由 `canonicalize` 兜住 `..`
fn rel_key(root: &Path, p: &Path) -> Option<String> {
    let root_c = std::fs::canonicalize(root).ok()?;
    let abs = std::fs::canonicalize(p).ok()?;
    let rel = abs.strip_prefix(&root_c).ok()?;
    Some(rel.to_string_lossy().replace('\\', "/").to_lowercase())
}

/// 磁盘上有、但没人引用的图片
pub fn unused_images(root: &Path) -> Vec<PathBuf> {
    let s = scan(root);
    s.images
        .into_iter()
        .filter(|p| {
            rel_key(root, p)
                .map(|k| !s.refs.contains(&k))
                .unwrap_or(false)
        })
        .collect()
}

// ─── 账本 ───────────────────────────────────────────────────────────────

pub const TRASH: &str = ".trash";
const LEDGER: &str = "index.tsv";

/// 把一批图片移到 `<root>/.trash/`，并记一笔账。返回成功移动的数量。
pub fn move_to_trash(root: &Path, files: &[PathBuf]) -> usize {
    let trash = root.join(TRASH);
    if std::fs::create_dir_all(&trash).is_err() {
        return 0;
    }
    let mut ledger = String::new();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ledger.push_str(&format!("b\t{stamp}\n"));
    let mut moved = 0;
    for f in files {
        let Some(name) = f.file_name() else {
            continue;
        };
        let mut dest = trash.join(name);
        let mut n = 1;
        while dest.exists() {
            let stem = f
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let ext = f
                .extension()
                .map(|s| format!(".{}", s.to_string_lossy()))
                .unwrap_or_default();
            dest = trash.join(format!("{stem}({n}){ext}"));
            n += 1;
        }
        if std::fs::rename(f, &dest).is_ok() {
            let from = f
                .strip_prefix(root)
                .unwrap_or(f)
                .to_string_lossy()
                .replace('\\', "/");
            let to = dest
                .strip_prefix(root)
                .unwrap_or(&dest)
                .to_string_lossy()
                .replace('\\', "/");
            ledger.push_str(&format!("f\t{to}\t{from}\n"));
            moved += 1;
        }
    }
    if moved > 0 {
        let path = trash.join(LEDGER);
        let mut old = std::fs::read_to_string(&path).unwrap_or_default();
        old.push_str(&ledger);
        let _ = std::fs::write(&path, old);
    }
    moved
}

/// 撤销最近一批：把账本里最后一批的文件搬回原位，并把这批从账本里删掉。
pub fn undo_last(root: &Path) -> usize {
    let path = root.join(TRASH).join(LEDGER);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return 0;
    };
    let lines: Vec<&str> = text.lines().collect();
    let Some(start) = lines.iter().rposition(|l| l.starts_with("b\t")) else {
        return 0;
    };
    let mut restored = 0;
    let keep: Vec<&str> = lines[..start].to_vec();
    for line in lines[start + 1..].iter().rev() {
        let mut it = line.split('\t');
        if it.next() != Some("f") {
            continue;
        }
        let (Some(to), Some(from)) = (it.next(), it.next()) else {
            continue;
        };
        let dest = root.join(from);
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(root.join(to), &dest).is_ok() {
            restored += 1;
        }
    }
    let mut out = keep.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    let _ = std::fs::write(&path, out);
    restored
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs_from_markdown_and_html() {
        let src =
            "正文 ![图](img/a.png) 还有 ![t](./b%20c.jpg \"标题\")\n<img src=\"c.gif\" width=20>";
        let r = image_refs(src);
        assert_eq!(r, vec!["img/a.png", "./b%20c.jpg", "c.gif"]);
    }

    #[test]
    fn nested_brackets_in_alt_text() {
        assert_eq!(image_refs("![a [b] c](x.png)"), vec!["x.png"]);
    }

    #[test]
    fn unused_and_ledger_round_trip() {
        let root = std::env::temp_dir().join(format!("mdgcd{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("img")).unwrap();
        std::fs::write(root.join("a.md"), "![](img/used.png)").unwrap();
        std::fs::write(root.join("img/used.png"), b"x").unwrap();
        std::fs::write(root.join("img/orphan.png"), b"y").unwrap();
        let un = unused_images(&root);
        assert_eq!(un.len(), 1, "{un:?}");
        assert_eq!(move_to_trash(&root, &un), 1);
        assert!(!root.join("img/orphan.png").exists());
        assert_eq!(undo_last(&root), 1);
        assert!(root.join("img/orphan.png").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
