//! 静态站点导出：`index.html`（书目 + 目录）+ `chapters/ch-NN.html` + `assets/...` + `style.css`。
//!
//! 同一批 `.md` 从 `Document` 模型直接翻成多页站点，不改写源文件。
//! 与 EPUB 共用章节顺序、图片清单与 wiki 解析；图片缺失时站点保留原 `src`
//! （作者双击打开就能看出是哪张图缺了），问题另由 `check_book` 列清单。

use std::collections::HashMap;

use super::CSS;
use super::book::{WikiTable, bundle_images};
use super::{Book, Chapter, ExportBundle, HEAD_SCRIPTS, MdLink, RenderCtx, body_html_ctx, escape};

fn lang_of(book: &Book) -> &str {
    let l = book.language.trim();
    if l.is_empty() { "zh-CN" } else { l }
}

const SITE_EXTRA: &str = r#"
.toc { line-height: 2.1; padding-left: 1.4em; }
.toc a { text-decoration: none; }
.book-index h1 { margin-top: 0; }
.book-index .author { color: #5b5b63; }
.book-index .description { color: #5b5b63; }
.book-index .cover { display: block; max-width: 240px; margin: 0 auto 24px; border-radius: 4px; }
a.wiki { border-bottom: 1px dashed #1a73e8; text-decoration: none; }
.chapter-nav { display: flex; justify-content: space-between; gap: 12px; font-size: 0.9em; margin: 0 0 1.5em; }
.chapter-nav a { text-decoration: none; }
.chapter-nav .next { margin-left: auto; }
.missing-image { color: #9aa0a6; }
"#;

pub(crate) fn build(book: &Book) -> ExportBundle {
    let mut bundle = ExportBundle::default();
    let images = bundle_images(book);

    let synthetic: Option<Vec<Chapter>> = if book.chapters.is_empty() {
        Some(vec![Chapter::new(
            book.effective_title(),
            std::path::PathBuf::new(),
            crate::model::Document::new(),
        )])
    } else {
        None
    };
    let chapters: &[Chapter] = synthetic.as_deref().unwrap_or(&book.chapters);
    let wiki = WikiTable::new(chapters);
    let titles: Vec<String> = chapters
        .iter()
        .enumerate()
        .map(|(i, ch)| ch.display_title(i))
        .collect();

    // 章节在 chapters/ 下，图片在 assets/ 下
    let mut src_map: HashMap<String, String> = HashMap::new();
    for (url, idx) in &images.by_url {
        src_map.insert(
            url.clone(),
            format!("../assets/{}", images.assets[*idx].asset),
        );
    }
    let href_of = |i: usize| format!("ch-{:02}.html", i + 1);
    // 章节页同在 chapters/ 下：把 `./02-旧桥.md` 这类相对链接指到对应页，别再指向 404 的 .md
    let md_href = |href: &str| -> Option<String> {
        let name = super::link_file_name(href);
        chapters
            .iter()
            .position(|c| {
                c.source_path
                    .file_name()
                    .map(|f| f.to_string_lossy().to_ascii_lowercase() == name)
                    .unwrap_or(false)
            })
            .map(href_of)
    };
    let ctx = RenderCtx {
        images: Some(&src_map),
        // 站点保留原 src，让缺图在浏览器里可见；告警由 check 列
        drop_missing_images: false,
        wiki: Some((&wiki, &href_of)),
        xhtml: false,
        md_links: MdLink::Remap(&md_href),
        mermaid: true,
    };

    for (i, ch) in chapters.iter().enumerate() {
        let body = body_html_ctx(&ch.doc, &ctx);
        let page = chapter_page(book, &titles, i, &body);
        bundle.push_text(format!("chapters/ch-{:02}.html", i + 1), page);
    }

    bundle.push_text("index.html", index_page(book, chapters, &titles, &images));
    let mut css = String::from(CSS);
    css.push_str(SITE_EXTRA);
    bundle.push_text("style.css", css);
    for asset in &images.assets {
        bundle.push(format!("assets/{}", asset.asset), asset.bytes.clone());
    }
    bundle
}

fn index_page(
    book: &Book,
    chapters: &[Chapter],
    titles: &[String],
    images: &super::book::BundledImages,
) -> String {
    let title = book.effective_title();
    let author = book.effective_author();
    let cover = book
        .cover_url()
        .and_then(|u| images.by_url.get(u))
        .map(|idx| {
            format!(
                "<img class=\"cover\" src=\"assets/{}\" alt=\"封面\">\n",
                escape(&images.assets[*idx].asset)
            )
        })
        .unwrap_or_default();
    let byline = if author.is_empty() {
        String::new()
    } else {
        format!("<p class=\"author\">{}</p>\n", escape(&author))
    };
    let desc = match book.description() {
        Some(d) => format!("<p class=\"description\">{}</p>\n", escape(d)),
        None => String::new(),
    };
    let mut toc = String::new();
    for (i, _ch) in chapters.iter().enumerate() {
        toc.push_str(&format!(
            "<li><a href=\"chapters/ch-{:02}.html\">{}</a></li>\n",
            i + 1,
            escape(&titles[i])
        ));
    }
    format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{title}</title>\n<style>\n{css}\n{extra}</style>\n</head>\n<body>\n\
<main class=\"book-index\">\n{cover}<h1>{title}</h1>\n{byline}{desc}<ol class=\"toc\">\n{toc}</ol>\n</main>\n</body>\n</html>\n",
        lang = escape(lang_of(book)),
        title = escape(&title),
        css = CSS,
        extra = SITE_EXTRA,
        cover = cover,
        byline = byline,
        desc = desc,
        toc = toc
    )
}

fn chapter_page(book: &Book, titles: &[String], idx: usize, body: &str) -> String {
    let book_title = book.effective_title();
    let prev = if idx > 0 {
        format!(
            "<a class=\"prev\" href=\"ch-{:02}.html\">← {}</a>",
            idx,
            escape(&titles[idx - 1])
        )
    } else {
        String::new()
    };
    let next = if idx + 1 < titles.len() {
        format!(
            "<a class=\"next\" href=\"ch-{:02}.html\">{}</a>",
            idx + 2,
            escape(&titles[idx + 1])
        )
    } else {
        String::new()
    };
    let nav_top = format!(
        "<nav class=\"chapter-nav\"><a href=\"../index.html\">目录</a>{prev}{next}</nav>\n"
    );
    format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{chapter} · {book}</title>\n<link rel=\"stylesheet\" href=\"../style.css\">\n{scripts}</head>\n<body>\n<main>\n{nav}<article>\n{body}</article>\n{nav}</main>\n</body>\n</html>\n",
        lang = escape(lang_of(book)),
        chapter = escape(&titles[idx]),
        book = escape(&book_title),
        scripts = HEAD_SCRIPTS,
        nav = nav_top,
        body = body
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{Target, build_bundle};

    fn sample_book() -> Book {
        let mut book = Book::new("仙坪谷")
            .with_author("测试作者")
            .with_meta("简介", "一本样书。");
        book.push_chapter(
            "第一章 山雾",
            "01-山雾.md",
            "# 第一章 山雾\n\n见 [[02-旧桥]]。\n\n![插图](./images/a.png)\n",
        );
        book.push_chapter("第二章 旧桥", "02-旧桥.md", "# 第二章 旧桥\n\n正文。\n");
        book.push_image("./images/a.png", b"PNGDATA".to_vec());
        book
    }

    #[test]
    fn site_has_index_chapters_assets_css() {
        let book = sample_book();
        let bundle = build(&book);
        assert_eq!(
            bundle.paths(),
            vec![
                "chapters/ch-01.html",
                "chapters/ch-02.html",
                "index.html",
                "style.css",
                "assets/a.png"
            ]
        );
        let index = bundle.get_text("index.html").unwrap();
        assert!(index.contains("<h1>仙坪谷</h1>"), "{index}");
        assert!(index.contains("href=\"chapters/ch-01.html\""), "{index}");
        assert!(index.contains("href=\"chapters/ch-02.html\""), "{index}");
        assert!(index.contains("一本样书"), "{index}");

        let ch1 = bundle.get_text("chapters/ch-01.html").unwrap();
        // 图片指向 ../assets/，wiki 指向同目录章节页
        assert!(ch1.contains("src=\"../assets/a.png\""), "{ch1}");
        assert!(ch1.contains("href=\"ch-02.html\">02-旧桥</a>"), "{ch1}");
        assert!(ch1.contains("href=\"../index.html\""), "{ch1}");
        assert!(bundle.get("assets/a.png") == Some(&b"PNGDATA"[..]));

        let ch2 = bundle.get_text("chapters/ch-02.html").unwrap();
        assert!(ch2.contains("href=\"ch-01.html\""), "{ch2}");
        assert!(ch2.contains("class=\"prev\""), "{ch2}");
    }

    #[test]
    fn missing_image_keeps_original_src_and_warns() {
        let mut book = Book::new("t");
        book.push_chapter("一", "01.md", "![缺图](./nope.png)\n");
        let bundle = build_bundle(Target::Site, &book);
        let ch = bundle.get_text("chapters/ch-01.html").unwrap();
        assert!(ch.contains("src=\"./nope.png\""), "{ch}");
        assert!(
            bundle.warnings.iter().any(|w| w.contains("缺图")),
            "{:?}",
            bundle.warnings
        );
    }

    #[test]
    fn relative_md_link_points_at_chapter_page() {
        let mut book = Book::new("仙坪谷");
        book.push_chapter(
            "第一章 山雾",
            "01-山雾.md",
            "# 第一章 山雾\n\n见 [旧桥](./02-旧桥.md) 与 [书外](./别处.md)。\n",
        );
        book.push_chapter("第二章 旧桥", "02-旧桥.md", "# 第二章 旧桥\n\n正文。\n");
        let bundle = build_bundle(Target::Site, &book);
        let ch1 = bundle.get_text("chapters/ch-01.html").unwrap();
        assert!(ch1.contains("href=\"ch-02.html\">旧桥</a>"), "{ch1}");
        // 不是本书章节：不留打不开的 .md 链接，退成纯文本
        assert!(!ch1.contains("别处.md"), "{ch1}");
        assert!(ch1.contains("书外"), "{ch1}");
    }

    #[test]
    fn empty_book_still_generates_index() {
        let book = Book::new("空");
        let bundle = build_bundle(Target::Site, &book);
        assert!(
            bundle
                .get_text("index.html")
                .unwrap()
                .contains("<h1>空</h1>")
        );
        assert!(bundle.warnings.iter().any(|w| w.contains("空书")));
    }
}
