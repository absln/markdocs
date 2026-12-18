//! 成书导出接入层：把「当前项目 / 当前文档」组装成 core 的 `Book`，再把导出产物写到用户选的位置。
//!
//! 为什么组装放在 app 而不是 core：文件系统遍历（项目根、章节顺序、图片递归查找）
//! 属于 IO，core 的 `export` 保持纯函数——同样的 `Book` 得到同样的字节。
//! 这一层只做三件事：读 `.md`、按 `project.md` 排章节、解析图片字节；
//! 所有改写/打包逻辑都在 `markdocs_core::export`，导出过程绝不写回源 `.md`。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use markdocs_core::export::{self, Book, Chapter, ExportBundle, Target};
use markdocs_core::model::{BlockKind, Document};
use markdocs_core::project;

/// 一次导出的结果摘要
#[derive(Clone, Debug, Default)]
pub struct ExportSummary {
    pub dir: PathBuf,
    pub files: usize,
    /// 导出前只读检查 + 各格式的提醒（去重、保序）
    pub warnings: Vec<String>,
}

/// 从项目根组装整本书。
///
/// 章节顺序：`project.md` 的章节清单优先；清单为空时按项目内 `.md` 文件名排序。
/// 章节标题留空，由 `Chapter::display_title` 取首个标题块，没有标题再回退「第 N 章」。
pub fn book_from_project(root: &Path) -> Result<(Book, Vec<String>), String> {
    let meta = project::load_project(root);
    let mut notes = Vec::new();

    let chapter_paths: Vec<PathBuf> = match &meta {
        Some(m) if !m.chapters.is_empty() => {
            let mut v = Vec::new();
            for rel in &m.chapters {
                let p = root.join(rel);
                if p.is_file() {
                    v.push(p);
                } else {
                    notes.push(format!("章节清单里的文件不存在：{rel}"));
                }
            }
            v
        }
        _ => {
            let mut v = Vec::new();
            collect_md(root, 0, &mut v);
            v.sort_by_key(|p| p.to_string_lossy().to_lowercase());
            v
        }
    };
    if chapter_paths.is_empty() {
        return Err("项目里没有可导出的 Markdown 文件".to_string());
    }

    let title = meta
        .as_ref()
        .and_then(|m| m.title().map(|s| s.to_string()))
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            root.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "未命名书籍".to_string());

    let mut book = Book::new(title);
    if let Some(m) = &meta {
        if let Some(a) = m.meta.get("author").or_else(|| m.meta.get("作者")) {
            book.author = a.clone();
        }
        let mut sorted: BTreeMap<String, String> = BTreeMap::new();
        for (k, v) in &m.meta {
            sorted.insert(k.clone(), v.clone());
        }
        book.meta = sorted;
    }

    for p in &chapter_paths {
        match fs::read_to_string(p) {
            Ok(src) => {
                let doc = markdocs_core::editor::Editor::from_markdown(&src).doc;
                let base = p.parent().unwrap_or(root).to_path_buf();
                add_doc_images(&mut book, &doc, &base, Some(root));
                book.chapters.push(Chapter::new("", p.clone(), doc));
            }
            Err(e) => notes.push(format!("读不了 {}：{e}", p.display())),
        }
    }
    if book.chapters.is_empty() {
        return Err("项目里没有可读的章节".to_string());
    }

    // 封面：相对项目根或递归查找（与正文图片同一套规则）
    if let Some(cover) = book
        .meta
        .get("cover")
        .or_else(|| book.meta.get("封面"))
        .cloned()
    {
        if !book.images.iter().any(|i| i.url == cover) {
            if let Some(path) = project::resolve_image(root, Some(root), &cover) {
                if let Ok(bytes) = fs::read(&path) {
                    book.push_image(cover, bytes);
                }
            }
        }
    }
    Ok((book, notes))
}

/// 没有项目时：当前文档单独成书（导出仍可用，单章）。
pub fn book_from_doc(doc: &Document, path: Option<&Path>, title: &str) -> Book {
    let title = if title.trim().is_empty() {
        "未命名书籍".to_string()
    } else {
        title.to_string()
    };
    let mut book = Book::new(title);
    let base = path
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let root = path.and_then(project::project_root_for);
    let source = path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("<未保存>.md"));
    add_doc_images(&mut book, doc, &base, root.as_deref());
    book.chapters.push(Chapter::new("", source, doc.clone()));
    book
}

/// 按当前状态组装：有项目根 → 整本书；否则当前文档。
pub fn build_book(
    root: Option<&Path>,
    doc: &Document,
    path: Option<&Path>,
    title: &str,
) -> Result<(Book, Vec<String>), String> {
    match root {
        Some(r) => book_from_project(r),
        None => Ok((book_from_doc(doc, path, title), Vec::new())),
    }
}

fn collect_md(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 || out.len() >= 3000 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut items: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    items.sort();
    for p in items {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if p.is_dir() {
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            collect_md(&p, depth + 1, out);
        } else {
            let lower = name.to_lowercase();
            if (lower.ends_with(".md") || lower.ends_with(".markdown"))
                && !name.eq_ignore_ascii_case(project::PROJECT_MARKER)
            {
                out.push(p);
            }
        }
    }
}

fn add_doc_images(book: &mut Book, doc: &Document, base_dir: &Path, root: Option<&Path>) {
    let mut urls: Vec<String> = Vec::new();
    for b in &doc.blocks {
        if matches!(b.kind, BlockKind::Image) {
            let u = b.text.trim();
            if !u.is_empty() {
                urls.push(u.to_string());
            }
        }
        for im in &b.images {
            let u = im.url.trim();
            if !u.is_empty() {
                urls.push(u.to_string());
            }
        }
    }
    let mut seen: HashSet<String> = book.images.iter().map(|i| i.url.clone()).collect();
    for url in urls {
        if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("data:") {
            continue;
        }
        if !seen.insert(url.clone()) {
            continue;
        }
        let Some(path) = project::resolve_image(base_dir, root, &url) else {
            continue;
        };
        if let Ok(bytes) = fs::read(&path) {
            book.push_image(url, bytes);
        }
    }
}

/// 把整包产物写进目录（静态站点、以及一次导出全部形态时用）。
/// 拒绝带 `..` 或绝对路径的条目，防止导出物越出目标目录。
pub fn write_bundle_to_dir(dir: &Path, bundle: &ExportBundle) -> Result<usize, String> {
    fs::create_dir_all(dir).map_err(|e| format!("建目录失败：{e}"))?;
    let mut n = 0usize;
    for (rel, data) in &bundle.files {
        let rp = Path::new(rel);
        if rp.is_absolute() || rel.split(['/', '\\']).any(|s| s == "..") {
            return Err(format!("非法导出条目：{rel}"));
        }
        let out = dir.join(rp);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("建目录失败：{e}"))?;
        }
        fs::write(&out, data).map_err(|e| format!("写入 {} 失败：{e}", out.display()))?;
        n += 1;
    }
    Ok(n)
}

/// 导出一个目标所需的所有产物写到 `out_dir`（单文件形态也就是一个文件）。
/// 界面走 `export_target` 的存盘对话框；这里留给单测与后续命令行/批量导出复用。
#[allow(dead_code)]
pub fn export_to_dir(
    root: Option<&Path>,
    doc: &Document,
    path: Option<&Path>,
    title: &str,
    target: Target,
    out_dir: &Path,
) -> Result<ExportSummary, String> {
    let (book, mut warnings) = build_book(root, doc, path, title)?;
    let bundle = export::build_bundle(target, &book);
    let files = write_bundle_to_dir(out_dir, &bundle)?;
    dedup_extend(&mut warnings, &bundle.warnings);
    Ok(ExportSummary {
        dir: out_dir.to_path_buf(),
        files,
        warnings,
    })
}

/// 一次导出全部形态到 `out_dir/{html,docx,epub,site}`（调试钩子用，也方便冒烟）。
pub fn export_all(
    root: Option<&Path>,
    doc: &Document,
    path: Option<&Path>,
    title: &str,
    out_dir: &Path,
) -> Result<ExportSummary, String> {
    let (book, mut warnings) = build_book(root, doc, path, title)?;
    let mut total_files = 0usize;
    for (sub, target) in [
        ("html", Target::Html),
        ("docx", Target::Docx),
        ("epub", Target::Epub),
        ("site", Target::Site),
    ] {
        let bundle = export::build_bundle(target, &book);
        let dir = out_dir.join(sub);
        total_files += write_bundle_to_dir(&dir, &bundle).map_err(|e| format!("{sub}：{e}"))?;
        dedup_extend(&mut warnings, &bundle.warnings);
    }
    Ok(ExportSummary {
        dir: out_dir.to_path_buf(),
        files: total_files,
        warnings,
    })
}

/// 文件名安全化：保留字母数字（含中文）、`_`、`.`，其余压成 `-`。
pub fn safe_name_of(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.trim().chars() {
        if c.is_alphanumeric() || c == '_' || c == '.' {
            out.push(c);
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_matches(|c: char| c == '-' || c == '.').to_string();
    if out.is_empty() {
        "book".to_string()
    } else {
        out
    }
}

fn dedup_extend(into: &mut Vec<String>, more: &[String]) {
    for w in more {
        if !into.contains(w) {
            into.push(w.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("markdocs-export-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample_project(tag: &str) -> PathBuf {
        let d = tmpdir(tag);
        fs::write(
            d.join("project.md"),
            "---\ntitle: 测试书\nauthor: 测试作者\ncover: images/cover.png\n---\n\n- 02-late.md\n- 01-first.md\n",
        )
        .unwrap();
        fs::create_dir_all(d.join("images")).unwrap();
        fs::create_dir_all(d.join("notes")).unwrap();
        fs::write(
            d.join("01-first.md"),
            "# 第一章\n\n正文内容 `code`\n\n![](./pic.png)\n".as_bytes(),
        )
        .unwrap();
        fs::write(
            d.join("02-late.md"),
            "# 第二章\n\n另见 [[01-first]]\n".as_bytes(),
        )
        .unwrap();
        fs::write(d.join("notes/orphan.md"), "# 未列入清单\n".as_bytes()).unwrap();
        // 平级 images/ 目录里的图片：靠项目根递归找到
        fs::write(d.join("images/pic.png"), b"\x89PNG\r\n\x1a\nfake").unwrap();
        fs::write(d.join("images/cover.png"), b"\x89PNG\r\n\x1a\ncover").unwrap();
        d
    }

    #[test]
    fn project_book_uses_manifest_order_meta_and_resolved_images() {
        let d = sample_project("book");
        let (book, notes) = book_from_project(&d).unwrap();
        assert_eq!(book.effective_title(), "测试书");
        assert_eq!(book.effective_author(), "测试作者");
        let names: Vec<String> = book
            .chapters
            .iter()
            .map(|c| {
                c.source_path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        assert_eq!(names, vec!["02-late.md", "01-first.md"], "清单顺序优先");
        assert!(notes.is_empty(), "{notes:?}");
        // 两个引用图（cover + ./pic.png）都被解析并读到字节
        let urls: Vec<&str> = book.images.iter().map(|i| i.url.as_str()).collect();
        assert!(urls.contains(&"./pic.png"), "{urls:?}");
        assert!(urls.contains(&"images/cover.png"), "{urls:?}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn export_all_writes_four_targets_and_never_touches_sources() {
        let d = sample_project("all");
        let before = fs::read_to_string(d.join("01-first.md")).unwrap();
        let out = tmpdir("all-out");
        let (book, _) = book_from_project(&d).unwrap();
        // 用 export_all 的同一路径：直接取当前书
        let mut total = 0usize;
        for (sub, target) in [
            ("html", Target::Html),
            ("docx", Target::Docx),
            ("epub", Target::Epub),
            ("site", Target::Site),
        ] {
            let bundle = export::build_bundle(target, &book);
            total += write_bundle_to_dir(&out.join(sub), &bundle).unwrap();
        }
        assert!(out.join("html/index.html").is_file());
        let docx = fs::read_dir(out.join("docx"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(docx.extension().unwrap(), "docx");
        let epub = fs::read_dir(out.join("epub"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(epub.extension().unwrap(), "epub");
        assert!(out.join("site/index.html").is_file());
        assert!(out.join("site/chapters").is_dir());
        assert!(
            total >= 6,
            "应写出 html/docx/epub + 站点多文件，实际 {total}"
        );
        assert_eq!(
            fs::read_to_string(d.join("01-first.md")).unwrap(),
            before,
            "源 md 不被改写"
        );
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn export_to_dir_reports_warnings_for_broken_wiki() {
        let d = tmpdir("warn");
        fs::write(d.join("project.md"), "title: 断链书\n").unwrap();
        fs::write(d.join("a.md"), "# 一\n\n见 [[不存在]]\n").unwrap();
        let out = tmpdir("warn-out");
        let book = book_from_project(&d).unwrap().0;
        let bundle = export::build_bundle(Target::Epub, &book);
        let _ = write_bundle_to_dir(&out, &bundle).unwrap();
        assert!(
            bundle.warnings.iter().any(|w| w.contains("断链")),
            "{:?}",
            bundle.warnings
        );
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn single_doc_fallback_builds_one_chapter_book() {
        let d = tmpdir("single");
        let p = d.join("solo.md");
        fs::write(&p, "# 单篇\n\n内容").unwrap();
        let doc = markdocs_core::editor::Editor::from_markdown("# 单篇\n\n内容").doc;
        let book = book_from_doc(&doc, Some(&p), "单篇");
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.effective_title(), "单篇");
        let bundle = export::build_bundle(Target::Epub, &book);
        assert!(bundle.files[0].0.ends_with(".epub"));
        // 无项目根的 build_book 走单篇
        let (b2, notes) = build_book(None, &doc, Some(&p), "单篇").unwrap();
        assert!(notes.is_empty());
        assert_eq!(b2.chapters.len(), 1);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn write_bundle_rejects_path_traversal() {
        let out = tmpdir("trav");
        let mut b = ExportBundle::default();
        b.push_text("../escape.md", "x");
        assert!(write_bundle_to_dir(&out, &b).is_err());
        assert!(!out.join("../escape.md").exists());
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn export_all_entry_point_writes_summary() {
        let d = sample_project("entry");
        let out = tmpdir("entry-out");
        let (book, _) = book_from_project(&d).unwrap();
        let doc = book.chapters[0].doc.clone();
        let summary = export_all(
            Some(&d),
            &doc,
            Some(&book.chapters[0].source_path),
            "测试书",
            &out,
        )
        .unwrap();
        assert!(summary.files >= 6);
        assert_eq!(summary.dir, out);
        assert!(out.join("epub").is_dir() && out.join("site/index.html").is_file());
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&out);
    }
}
