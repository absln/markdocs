//! 打印友好的单文件 HTML：全部章节连续排版、图片内嵌为 data URI（不依赖相对路径），
//! 可直接离线打开、用浏览器打印/另存 PDF，同时作为 `Target::Html` 的产物。
//!
//! 不内置 PDF 引擎；分页交给浏览器打印（文案统一写"经系统打印获得 PDF"）。

use std::collections::HashMap;

use super::book::{WikiTable, bundle_images};
use super::{Book, CSS, Chapter, HEAD_SCRIPTS, MdLink, RenderCtx, body_html_ctx, escape};
use crate::model::BlockKind;

fn lang_of(book: &Book) -> &str {
    let l = book.language.trim();
    if l.is_empty() { "zh-CN" } else { l }
}

const PRINT_EXTRA: &str = r#"
@page { size: A4; margin: 20mm 18mm; }
.book-title { text-align: center; margin: 2em 0 0.3em; }
.book-author { text-align: center; color: #5b5b63; margin-bottom: 3em; }
.chapter-title { margin-top: 1.2em; }
a.wiki { border-bottom: 1px dotted #1a73e8; text-decoration: none; }
.missing-image { color: #9aa0a6; }
@media print {
  body {
    background: #fff; color: #000;
    /* 不让浏览器「省墨」把灰底代码块、表头底色刷掉——打印稿要和屏幕上一致 */
    -webkit-print-color-adjust: exact;
    print-color-adjust: exact;
  }
  main { max-width: none; padding: 0; }
  .chapter + .chapter { page-break-before: always; break-before: page; }
  .book-title { margin-top: 0; }
  a { color: inherit; text-decoration: none; }
  /* 纸有固定宽度：长代码行必须折行，否则会被页面右边缘切掉（截断比折行难看得多）。
     同时要关掉屏幕上的 `overflow-x: auto`——滚动容器在打印时会被裁切/错位，
     折行后的续行会跑到灰底外面去。 */
  pre {
    /* 纸宽固定：屏幕上的 `overflow-x: auto` 在打印里会裁切长行，改成折行；
       `box-sizing: border-box` 保证 16px 内边距算在版心内，灰底不会溢到页边。 */
    box-sizing: border-box;
    max-width: 100%;
    margin: 1em 0;
    overflow: visible;
    white-space: pre-wrap;
  }
  code { white-space: pre-wrap; }
  table { max-width: 100%; }
  img { max-width: 100%; }
  /* 一张表翻页时重复表头，读者不用回头找列名 */
  thead { display: table-header-group; }
  /* 别把一个代码块 / 引用 / 表格从中间劈成两页 */
  pre, blockquote, table, figure, img { break-inside: avoid; page-break-inside: avoid; }
  /* 标题别孤零零留在页底 */
  h1, h2, h3, h4 { break-after: avoid; page-break-after: avoid; }
  /* 段落翻页时至少留三行在页底、三行带过页首，避免单行孤悬 */
  p, li { orphans: 3; widows: 3; }
}
"#;

/// 整本书 → 一个自包含 HTML 字符串（图片 data URI）。
pub(crate) fn print_html(book: &Book) -> String {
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

    let mut data_map: HashMap<String, String> = HashMap::new();
    for (url, idx) in &images.by_url {
        let a = &images.assets[*idx];
        data_map.insert(
            url.clone(),
            format!("data:{};base64,{}", a.mime, base64(&a.bytes)),
        );
    }
    let href_of = |i: usize| format!("#chapter-{}", i + 1);
    let ctx = RenderCtx {
        images: Some(&data_map),
        // 保留原 src 可见，告警由 check 列；单文件里不隐藏缺图
        drop_missing_images: false,
        wiki: Some((&wiki, &href_of)),
        xhtml: false,
        // 单文件里没有对应页，相对 .md 链接降级成纯文本
        md_links: MdLink::Drop,
        mermaid: true,
    };

    let mut sections = String::new();
    for (i, ch) in chapters.iter().enumerate() {
        let body = body_html_ctx(&ch.doc, &ctx);
        let title = ch.display_title(i);
        // 章节标题已经作为正文首块出现时不再重复加 <h2>，避免目录里两个同名大标题
        let starts_with_title = ch
            .doc
            .blocks
            .iter()
            .find(|b| !b.text.trim().is_empty() || !matches!(b.kind, BlockKind::LinkDef))
            .map(|b| matches!(b.kind, BlockKind::Heading(_)) && b.text.trim() == title.trim())
            .unwrap_or(false);
        let heading = if starts_with_title {
            String::new()
        } else {
            format!("<h2 class=\"chapter-title\">{}</h2>\n", escape(&title))
        };
        sections.push_str(&format!(
            "<section class=\"chapter\" id=\"chapter-{}\">\n{heading}{body}</section>\n",
            i + 1
        ));
    }

    let title = book.effective_title();
    let author = book.effective_author();
    let byline = if author.is_empty() {
        String::new()
    } else {
        format!("<p class=\"book-author\">{}</p>\n", escape(&author))
    };
    format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{title}</title>\n<style>\n{css}\n{extra}</style>\n{scripts}</head>\n<body>\n<main>\n\
<h1 class=\"book-title\">{title}</h1>\n{byline}{sections}</main>\n</body>\n</html>\n",
        lang = escape(lang_of(book)),
        title = escape(&title),
        css = CSS,
        extra = PRINT_EXTRA,
        scripts = HEAD_SCRIPTS,
        byline = byline,
        sections = sections
    )
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{Target, build_bundle};

    fn sample_book() -> Book {
        let mut book = Book::new("仙坪谷").with_author("测试作者");
        book.push_chapter(
            "第一章 山雾",
            "01-山雾.md",
            "# 第一章 山雾\n\n见 [[02-旧桥]]。\n\n![插图](./images/a.png)\n",
        );
        book.push_chapter("第二章 旧桥", "02-旧桥.md", "没有标题的一章正文。\n");
        book.push_image("./images/a.png", b"Man".to_vec());
        book
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"hello"), "aGVsbG8=");
    }

    #[test]
    fn print_html_concatenates_chapters_embeds_images_and_links() {
        let html = print_html(&sample_book());
        assert!(
            html.contains("<h1 class=\"book-title\">仙坪谷</h1>"),
            "{html}"
        );
        assert!(html.contains("测试作者"), "{html}");
        assert!(html.contains("id=\"chapter-1\""), "{html}");
        assert!(html.contains("id=\"chapter-2\""), "{html}");
        // 图片 data URI 内嵌，不依赖任何相对路径
        assert!(
            html.contains("src=\"data:image/png;base64,TWFu\""),
            "{html}"
        );
        // 站内 wiki 链接变成页内锚点
        assert!(html.contains("href=\"#chapter-2\">02-旧桥</a>"), "{html}");
        // 第一章首块已是同名标题：不重复加；第二章没有标题：补一个
        assert!(
            !html.contains("<h2 class=\"chapter-title\">第一章 山雾</h2>"),
            "{html}"
        );
        assert!(
            html.contains("<h2 class=\"chapter-title\">第二章 旧桥</h2>"),
            "{html}"
        );
        assert!(html.contains("@page"), "{html}");
    }

    #[test]
    fn relative_md_link_degrades_to_text_in_single_file() {
        let mut book = Book::new("仙坪谷");
        book.push_chapter("一", "01-a.md", "# 一\n\n见 [旧桥](./02-b.md)。\n");
        let html = print_html(&book);
        // 单文件里没有章节页，留 href 只会点开 404
        assert!(!html.contains("href=\"./02-b.md\""), "{html}");
        assert!(html.contains("旧桥"), "{html}");
    }

    #[test]
    fn build_bundle_html_target_is_single_file() {
        let bundle = build_bundle(Target::Html, &sample_book());
        assert_eq!(bundle.paths(), vec!["index.html"]);
        let html = bundle.get_text("index.html").unwrap();
        assert!(html.contains("data:image/png;base64"));
        assert!(html.contains("id=\"chapter-2\""), "{html}");
        assert!(bundle.warnings.is_empty(), "{:?}", bundle.warnings);
    }
}
