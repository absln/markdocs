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
.book-title { text-align: center; margin: 2em 0 0.3em; }
.book-author { text-align: center; color: #5b5b63; margin-bottom: 3em; }
.chapter-title { margin-top: 1.2em; }
a.wiki { border-bottom: 1px dotted #1a73e8; text-decoration: none; }
.missing-image { color: #9aa0a6; }
/* 页眉里的章节名取当前页第一个标题（CSS GCPM 的 string-set），渲染器不支持就退化成空 */
.chapter-title, .chapter > h1, .chapter > h2 { string-set: chapter content(); }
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

/// 封面页与目录页的内置版式。`project.md` 里 `cover-style` / `toc-style` 选一套。
const COVER_TOC_CSS: &str = r#"
.cover-page { break-after: page; page-break-after: always; text-align: center; padding-top: 6em; }
.cover-page .cover-img { display: block; max-width: 220px; max-height: 320px; margin: 0 auto 2.4em; }
.cover-page .cover-title { font-size: 2.1em; font-weight: 700; line-height: 1.35; margin: 0 0 1.2em; }
.cover-page .cover-author { font-size: 1.05em; color: #5b5b63; }
.cover-classic .cover-title { border-top: 1px solid #cfcac2; border-bottom: 1px solid #cfcac2; padding: 0.6em 0; }
.cover-classic .cover-author { letter-spacing: 0.08em; }
.cover-modern { text-align: left; padding-top: 5em; border-left: 10px solid #1a73e8; padding-left: 2.2em; }
.cover-modern .cover-img { margin-left: 0; }
.cover-modern .cover-title { font-size: 2.6em; letter-spacing: -0.01em; }
.cover-modern .cover-author { margin-top: 1.4em; }
.cover-minimal .cover-title { font-size: 1.6em; font-weight: 500; margin-bottom: 3.2em; }
.cover-minimal .cover-author { font-size: 0.95em; }
.cover-page .cover-imprint { margin-top: 4em; font-size: 0.85em; color: #9aa0a6; }
.toc-page { break-after: page; page-break-after: always; }
.toc-page h2 { font-size: 1.5em; margin: 0 0 1.4em; }
.toc-page ol { list-style: none; padding: 0; margin: 0; line-height: 2.0; }
.toc-page a { text-decoration: none; color: inherit; }
.toc-numbered { counter-reset: toc; }
.toc-numbered li { counter-increment: toc; }
.toc-numbered li a::before { content: counter(toc) ".  "; color: #5b5b63; }
.toc-dotted li a::after { content: leader("·") target-counter(attr(href), page); }
"#;

fn meta_choice(book: &Book, keys: &[&str], allowed: &[&str], def: &str) -> String {
    let v = keys
        .iter()
        .find_map(|k| book.meta.get(*k))
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if allowed.contains(&v.as_str()) {
        v
    } else {
        def.to_string()
    }
}

/// 封面页：图（有就用）+ 书名 + 作者。三套版式只差 class。
fn cover_page(book: &Book, cover_src: Option<&str>) -> String {
    let style = meta_choice(
        book,
        &["cover-style", "封面版式"],
        &["classic", "modern", "minimal"],
        "classic",
    );
    let title = book.effective_title();
    let author = book.effective_author();
    let img = cover_src
        .map(|s| {
            format!(
                "\n<img class=\"cover-img\" src=\"{}\" alt=\"封面\">",
                escape(s)
            )
        })
        .unwrap_or_default();
    let byline = if author.is_empty() {
        String::new()
    } else {
        format!("\n<p class=\"cover-author\">{}</p>", escape(&author))
    };
    format!(
        "<section class=\"cover-page cover-{style}\">{img}\n<h1 class=\"cover-title\">{}</h1>{byline}\n\
<p class=\"cover-imprint\">{}</p></section>\n",
        escape(&title),
        escape(&title)
    )
}

/// 目录页：章节序 + 站内锚点，`toc-style` 决定编号与引导点页码。
fn toc_page(book: &Book, titles: &[String]) -> String {
    let style = meta_choice(
        book,
        &["toc-style", "目录版式"],
        &["plain", "numbered", "dotted"],
        "plain",
    );
    let heading = book
        .meta
        .get("toc-title")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "目录".to_string());
    let mut items = String::new();
    for (i, t) in titles.iter().enumerate() {
        items.push_str(&format!(
            "<li><a href=\"#chapter-{}\">{}</a></li>\n",
            i + 1,
            escape(t)
        ));
    }
    format!(
        "<section class=\"toc-page toc-{style}\">\n<h2>{}</h2>\n<ol>\n{items}</ol>\n</section>\n",
        escape(&heading)
    )
}

/// 纸张与页眉页脚：`project.md` 里 `page-size` / `page-margin` / `page-header` / `page-footer`。
/// 模板占位符：`{title}` 书名、`{chapter}` 当前页章节名、`{page}` 页码、`{pages}` 总页数。
///
/// 页眉页脚走 CSS Paged Media 的页边盒（`@top-center` / `@bottom-center`），
/// 支持该特性的打印引擎（WeasyPrint、Prince 等）能直接印出来；浏览器打印不认这块，
/// 页码交给浏览器打印对话框自带的页眉页脚。
fn page_css(book: &Book) -> String {
    let get = |keys: &[&str], def: &str| -> String {
        keys.iter()
            .find_map(|k| book.meta.get(*k))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| def.to_string())
    };
    // 纸张与边距只放行长度/纸张名允许的字符，避免配置写坏整段 CSS
    let only = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '%' | '-'))
            .collect()
    };
    let size = only(&get(&["page-size", "纸张"], "A4"));
    let margin = only(&get(&["page-margin", "页边距"], "20mm 18mm"));
    let header = get(&["page-header", "页眉"], "");
    let footer = get(&["page-footer", "页脚"], "第 {page} 页 / 共 {pages} 页");
    let title = book.effective_title();
    let mut css = format!("@page {{ size: {size}; margin: {margin};");
    if let Some(c) = page_box(&header, &title) {
        css.push_str(&format!("\n  @top-center {{ {c} }}"));
    }
    if let Some(c) = page_box(&footer, &title) {
        css.push_str(&format!("\n  @bottom-center {{ {c} }}"));
    }
    css.push_str("\n}\n");
    css
}

/// 把页眉页脚模板拼成 `content:` 的值：文字进引号，占位符换成 `counter()` / `string()`。
fn page_box(tpl: &str, title: &str) -> Option<String> {
    let tpl = tpl.replace("{title}", title);
    let mut items: Vec<String> = Vec::new();
    let mut lit = String::new();
    let mut rest = tpl.as_str();
    while let Some(i) = rest.find('{') {
        lit.push_str(&rest[..i]);
        let tail = &rest[i..];
        let (frag, used) = if tail.starts_with("{page}") {
            (Some("counter(page)"), 6)
        } else if tail.starts_with("{pages}") {
            (Some("counter(pages)"), 7)
        } else if tail.starts_with("{chapter}") {
            (Some("string(chapter)"), 9)
        } else {
            (None, 1)
        };
        match frag {
            Some(f) => {
                push_lit(&mut items, &mut lit);
                items.push(f.to_string());
            }
            None => lit.push('{'),
        }
        rest = &tail[used..];
    }
    lit.push_str(rest);
    push_lit(&mut items, &mut lit);
    (!items.is_empty())
        .then(|| format!("content: {}; font-size: 9pt; color: #555;", items.join(" ")))
}

fn push_lit(items: &mut Vec<String>, lit: &mut String) {
    if lit.trim().is_empty() {
        lit.clear();
        return;
    }
    let e = lit.replace('\\', "\\\\").replace('"', "\\\"");
    items.push(format!("\"{e}\""));
    lit.clear();
}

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
    let mut titles: Vec<String> = Vec::new();
    for (i, ch) in chapters.iter().enumerate() {
        let body = body_html_ctx(&ch.doc, &ctx);
        let title = ch.display_title(i);
        titles.push(title.clone());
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
    let cover_src = book.cover_url().and_then(|u| data_map.get(u));
    // 首页 = 封面页 + 目录页；两页只跟着书走，不跟章节数走
    let front = format!(
        "{}{}",
        cover_page(book, cover_src.map(|s| s.as_str())),
        toc_page(book, &titles)
    );
    let extra = format!("{}{}{}", page_css(book), COVER_TOC_CSS, PRINT_EXTRA);
    format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{title}</title>\n<style>\n{css}\n{extra}</style>\n{scripts}</head>\n<body>\n<main>\n\
{front}{sections}</main>\n</body>\n</html>\n",
        lang = escape(lang_of(book)),
        title = escape(&title),
        css = CSS,
        extra = extra,
        scripts = HEAD_SCRIPTS,
        front = front,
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
            html.contains("<h1 class=\"cover-title\">仙坪谷</h1>"),
            "{html}"
        );
        assert!(
            html.contains("class=\"cover-page cover-classic\""),
            "{html}"
        );
        assert!(html.contains("class=\"toc-page toc-plain\""), "{html}");
        assert!(html.contains("href=\"#chapter-2\""), "{html}");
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
    fn page_setup_from_meta_drives_at_page_boxes() {
        let book = Book::new("仙坪谷")
            .with_meta("page-size", "B5")
            .with_meta("page-margin", "25mm 20mm")
            .with_meta("page-header", "{title} / {chapter}")
            .with_meta("page-footer", "— {page} —");
        let html = print_html(&book);
        assert!(html.contains("size: B5; margin: 25mm 20mm;"), "{html}");
        assert!(
            html.contains("@top-center { content: \"仙坪谷 / \" string(chapter); font-size: 9pt;"),
            "{html}"
        );
        assert!(
            html.contains("@bottom-center { content: \"— \" counter(page) \" —\";"),
            "{html}"
        );
    }

    #[test]
    fn page_defaults_have_size_margins_and_page_numbers() {
        let html = print_html(&Book::new("t"));
        assert!(html.contains("size: A4; margin: 20mm 18mm;"), "{html}");
        assert!(html.contains("counter(pages)"), "{html}");
        // 没配页眉就不生成上页边盒
        assert!(!html.contains("@top-center"), "{html}");
    }

    #[test]
    fn page_config_rejects_css_breakout() {
        let book = Book::new("t").with_meta("page-size", "A4 } body { display:none ");
        let html = print_html(&book);
        assert!(!html.contains("display:none"), "{html}");
        assert!(html.contains("size: A4  body  displaynone;"), "{html}");
    }

    #[test]
    fn cover_and_toc_styles_come_from_meta() {
        let mut book = Book::new("仙坪谷").with_author("作者");
        book.push_chapter("一", "01.md", "# 一\n\n正文\n");
        book.push_chapter("二", "02.md", "# 二\n\n正文\n");
        book.push_image("./images/cover.png", b"PNG".to_vec());
        book.meta.insert("封面".into(), "./images/cover.png".into());
        book.meta.insert("cover-style".into(), "modern".into());
        book.meta.insert("toc-style".into(), "numbered".into());
        book.meta.insert("toc-title".into(), "本书目录".into());
        let html = print_html(&book);
        assert!(html.contains("class=\"cover-page cover-modern\""), "{html}");
        // 封面图也内嵌
        assert!(
            html.contains("<img class=\"cover-img\" src=\"data:image/png;base64,"),
            "{html}"
        );
        assert!(html.contains("class=\"toc-page toc-numbered\""), "{html}");
        assert!(html.contains("<h2>本书目录</h2>"), "{html}");
        // 非法值回落到默认版式
        book.meta.insert("cover-style".into(), "nope".into());
        let html = print_html(&book);
        assert!(html.contains("cover-classic"), "{html}");
        assert!(!html.contains("cover-nope"), "{html}");
    }

    #[test]
    fn dotted_toc_uses_leader_and_target_counter() {
        let mut book = Book::new("t");
        book.push_chapter("一", "01.md", "正文\n");
        book.meta.insert("toc-style".into(), "dotted".into());
        let html = print_html(&book);
        assert!(
            html.contains("leader(\"·\") target-counter(attr(href), page)"),
            "{html}"
        );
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
