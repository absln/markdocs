//! EPUB 3 打包：`mimetype`（首条目、Stored）+ `META-INF/container.xml` + `OEBPS/{content.opf, nav.xhtml, style.css, text/chNN.xhtml, images/...}`。
//!
//! 章节正文复用 `body_html_ctx(..., xhtml: true, drop_missing_images: true)`：
//! 空洞元素自闭合、图片只引用包内真实存在的资源、`[[wiki]]` 翻成 `chNN.xhtml`。
//! 缺图/断链不进包，告警由 `check_book` 统一产生并挂在 `ExportBundle.warnings`。

use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::PathBuf;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::book::{WikiTable, bundle_images, safe_stem};
use super::{Book, CSS, Chapter, ExportBundle, MdLink, RenderCtx, body_html_ctx, escape};
use crate::model::Document;

pub(crate) fn build(book: &Book) -> ExportBundle {
    let mut bundle = ExportBundle::default();
    let images = bundle_images(book);

    // 空书也要产出合法 EPUB（spine 不能为空）：补一个占位章，问题由 check 的"空书"告警说明
    let synthetic: Option<Vec<Chapter>> = if book.chapters.is_empty() {
        Some(vec![Chapter::new(
            book.effective_title(),
            PathBuf::new(),
            Document::new(),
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

    // 章节在 OEBPS/text/ 下，图片在 OEBPS/images/ 下 → 正文里的图片 src 是 `../images/<asset>`
    let mut src_map: HashMap<String, String> = HashMap::new();
    for (url, idx) in &images.by_url {
        let asset = &images.assets[*idx].asset;
        src_map.insert(url.clone(), format!("../images/{asset}"));
    }
    let href_of = |i: usize| format!("ch{:02}.xhtml", i + 1);

    // 1) mimetype：必须是第一个条目且不压缩
    bundle.push("mimetype", b"application/epub+zip".to_vec());

    // 2) META-INF/container.xml
    bundle.push_text(
        "META-INF/container.xml",
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n\
  <rootfiles>\n\
    <rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/>\n\
  </rootfiles>\n\
</container>\n",
    );

    // 3) 章节 XHTML
    // 章节页同在 OEBPS/text/ 下：相对 .md 链接改指对应 xhtml，别留一个打不开的 .md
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
            .map(|i| format!("ch{:02}.xhtml", i + 1))
    };
    for (i, ch) in chapters.iter().enumerate() {
        let ctx = RenderCtx {
            images: Some(&src_map),
            drop_missing_images: true,
            wiki: Some((&wiki, &href_of)),
            xhtml: true,
            md_links: MdLink::Remap(&md_href),
            // 包内没有前端脚本，mermaid 只能按代码块输出
            mermaid: false,
        };
        let body = body_html_ctx(&ch.doc, &ctx);
        let page = xhtml_page(&titles[i], &body, "../style.css", book.language.trim());
        bundle.push_text(format!("OEBPS/text/ch{:02}.xhtml", i + 1), page);
    }

    // 4) nav.xhtml（EPUB 3 目录）
    let mut nav_items = String::new();
    for (i, title) in titles.iter().enumerate() {
        nav_items.push_str(&format!(
            "<li><a href=\"text/ch{:02}.xhtml\">{}</a></li>\n",
            i + 1,
            escape(title)
        ));
    }
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"{lang}\" lang=\"{lang}\">\n\
<head><meta charset=\"utf-8\"/><title>目录</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head>\n\
<body>\n\
<nav epub:type=\"toc\" id=\"toc\"><h1>目录</h1>\n<ol>\n{items}</ol>\n</nav>\n\
</body>\n</html>\n",
        lang = escape(lang_of(book)),
        items = nav_items
    );
    bundle.push_text("OEBPS/nav.xhtml", nav);

    // 5) style.css
    bundle.push_text("OEBPS/style.css", CSS);

    // 6) content.opf
    let cover_asset = book
        .cover_url()
        .and_then(|u| images.by_url.get(u))
        .map(|idx| images.assets[*idx].asset.clone());
    let mut manifest = String::new();
    manifest.push_str("<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n");
    manifest.push_str("<item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n");
    for i in 0..chapters.len() {
        manifest.push_str(&format!(
            "<item id=\"ch{:02}\" href=\"text/ch{:02}.xhtml\" media-type=\"application/xhtml+xml\"/>\n",
            i + 1,
            i + 1
        ));
    }
    for (i, asset) in images.assets.iter().enumerate() {
        let props = if cover_asset.as_deref() == Some(asset.asset.as_str()) {
            " properties=\"cover-image\""
        } else {
            ""
        };
        manifest.push_str(&format!(
            "<item id=\"img{:02}\" href=\"images/{}\" media-type=\"{}\"{props}/>\n",
            i + 1,
            escape(&asset.asset),
            escape(&asset.mime)
        ));
    }
    let mut spine = String::new();
    for i in 0..chapters.len() {
        spine.push_str(&format!("<itemref idref=\"ch{:02}\"/>\n", i + 1));
    }

    let title = book.effective_title();
    let author = book.effective_author();
    let seed = format!("{}|{}|{}", title, author, titles.join("|"));
    let identifier = format!("urn:markdocs:{:016x}", fnv1a(&seed));
    let creator = if author.is_empty() {
        String::new()
    } else {
        format!("<dc:creator>{}</dc:creator>\n", escape(&author))
    };
    let description = match book.description() {
        Some(d) => format!("<dc:description>{}</dc:description>\n", escape(d)),
        None => String::new(),
    };
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"bookid\" xml:lang=\"{lang}\">\n\
<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
<dc:identifier id=\"bookid\">{identifier}</dc:identifier>\n\
<dc:title>{title}</dc:title>\n\
<dc:language>{lang}</dc:language>\n\
{creator}{description}<meta property=\"dcterms:modified\">{modified}</meta>\n\
</metadata>\n\
<manifest>\n{manifest}</manifest>\n\
<spine>\n{spine}</spine>\n\
</package>\n",
        lang = escape(lang_of(book)),
        identifier = escape(&identifier),
        title = escape(&title),
        modified = utc_timestamp_now(),
        manifest = manifest,
        spine = spine
    );
    bundle.push_text("OEBPS/content.opf", opf);

    // 7) 图片资源
    for asset in &images.assets {
        bundle.push(format!("OEBPS/images/{}", asset.asset), asset.bytes.clone());
    }

    // 8) 打成 zip：mimetype 保持第一条
    let entries = bundle.files.clone();
    let name = format!("{}.epub", safe_stem(&title));
    let mut out = ExportBundle::default();
    match pack_epub(entries) {
        Ok(packed) => out.push(name, packed),
        Err(e) => {
            out.push(name, Vec::new());
            out.warnings.push(e);
        }
    }
    out
}

fn lang_of(book: &Book) -> &str {
    let l = book.language.trim();
    if l.is_empty() { "zh-CN" } else { l }
}

fn xhtml_page(title: &str, body: &str, css_href: &str, lang: &str) -> String {
    let lang = if lang.trim().is_empty() {
        "zh-CN"
    } else {
        lang.trim()
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"{lang}\" lang=\"{lang}\">\n\
<head>\n<meta charset=\"utf-8\"/>\n<title>{title}</title>\n\
<link rel=\"stylesheet\" type=\"text/css\" href=\"{css}\"/>\n</head>\n\
<body>\n{body}</body>\n</html>\n",
        lang = escape(lang),
        title = escape(title),
        css = escape(css_href),
        body = body
    )
}

fn fnv1a(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn utc_timestamp_now() -> String {
    // 可复现构建：设了 SOURCE_DATE_EPOCH 就用它，否则取当前 UTC
    let secs = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        });
    utc_timestamp(secs)
}

pub(crate) fn utc_timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // civil_from_days（Howard Hinnant 的算法），不引时间库
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mth = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mth <= 2 { y + 1 } else { y };
    format!("{y:04}-{mth:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn pack_epub(entries: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        let method = if name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        // 可复现构建（golden 快照跨平台一致）：同 pack_docx，钉死 host system 与属性位。
        let opts = SimpleFileOptions::default()
            .compression_method(method)
            .system(zip::System::Unix)
            .unix_permissions(0o644);
        zip.start_file(name.as_str(), opts)
            .map_err(|e| format!("EPUB 打包失败：{e}"))?;
        zip.write_all(&data)
            .map_err(|e| format!("EPUB 打包失败：{e}"))?;
    }
    let cursor = zip.finish().map_err(|e| format!("EPUB 打包失败：{e}"))?;
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn sample_book() -> Book {
        let mut book = Book::new("仙坪谷").with_author("测试作者");
        book.push_chapter(
            "第一章 山雾",
            "01-山雾.md",
            "# 第一章 山雾\n\n见 [[02-旧桥|那座桥]]。\n\n![插图](./images/a.png)\n\n- 列表\n\n---\n",
        );
        book.push_chapter(
            "第二章 旧桥",
            "02-旧桥.md",
            "# 第二章 旧桥\n\n回到 [[01-山雾]]。\n\n| 键 | 值 |\n|---|---|\n| a | b |\n",
        );
        book.push_image("./images/a.png", b"\x89PNG fake".to_vec());
        book
    }

    fn entries(zip_bytes: &[u8]) -> Vec<(String, Vec<u8>, CompressionMethod)> {
        let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes.to_vec())).unwrap();
        let mut out = Vec::new();
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            let method = f.compression();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            out.push((name, data, method));
        }
        out
    }

    #[test]
    fn mimetype_is_first_and_stored() {
        let book = sample_book();
        let bundle = build(&book);
        assert_eq!(bundle.files.len(), 1);
        assert_eq!(bundle.files[0].0, "仙坪谷.epub");
        let es = entries(&bundle.files[0].1);
        assert_eq!(es[0].0, "mimetype");
        assert_eq!(es[0].1, b"application/epub+zip");
        assert_eq!(es[0].2, CompressionMethod::Stored);
        // 其他条目不应是 Stored 的 mimetype 副本
        let names: Vec<&str> = es.iter().map(|(n, _, _)| n.as_str()).collect();
        assert!(names.contains(&"META-INF/container.xml"), "{names:?}");
        assert!(names.contains(&"OEBPS/content.opf"), "{names:?}");
        assert!(names.contains(&"OEBPS/nav.xhtml"), "{names:?}");
        assert!(names.contains(&"OEBPS/style.css"), "{names:?}");
        assert!(names.contains(&"OEBPS/text/ch01.xhtml"), "{names:?}");
        assert!(names.contains(&"OEBPS/text/ch02.xhtml"), "{names:?}");
        assert!(names.contains(&"OEBPS/images/a.png"), "{names:?}");
    }

    #[test]
    fn opf_manifest_covers_all_files_and_spine_order() {
        let book = sample_book();
        let bundle = build(&book);
        let es = entries(&bundle.files[0].1);
        let opf = es
            .iter()
            .find(|(n, _, _)| n == "OEBPS/content.opf")
            .map(|(_, d, _)| String::from_utf8(d.clone()).unwrap())
            .unwrap();
        assert!(opf.contains("<dc:title>仙坪谷</dc:title>"), "{opf}");
        assert!(opf.contains("<dc:creator>测试作者</dc:creator>"), "{opf}");
        assert!(opf.contains("href=\"text/ch01.xhtml\""), "{opf}");
        assert!(opf.contains("href=\"text/ch02.xhtml\""), "{opf}");
        assert!(opf.contains("href=\"images/a.png\""), "{opf}");
        assert!(opf.contains("href=\"nav.xhtml\""), "{opf}");
        // spine 顺序 = 章节顺序
        let s1 = opf.find("idref=\"ch01\"").unwrap();
        let s2 = opf.find("idref=\"ch02\"").unwrap();
        assert!(s1 < s2, "{opf}");
        // 每个包内文件（除 mimetype/container/opf 自身）都在 manifest 里声明
        for (name, _, _) in &es {
            if let Some(rest) = name.strip_prefix("OEBPS/") {
                if rest == "content.opf" {
                    continue;
                }
                assert!(
                    opf.contains(&format!("href=\"{rest}\"")),
                    "manifest 漏了 {name}\n{opf}"
                );
            }
        }
    }

    #[test]
    fn xhtml_is_self_closed_and_links_rewritten() {
        let book = sample_book();
        let bundle = build(&book);
        let es = entries(&bundle.files[0].1);
        let ch1 = es
            .iter()
            .find(|(n, _, _)| n == "OEBPS/text/ch01.xhtml")
            .map(|(_, d, _)| String::from_utf8(d.clone()).unwrap())
            .unwrap();
        assert!(ch1.contains("<hr/>"), "{ch1}");
        assert!(ch1.contains("src=\"../images/a.png\""), "{ch1}");
        assert!(ch1.contains("alt=\"插图\""), "{ch1}");
        assert!(!ch1.contains("<hr>"), "空洞元素必须自闭合\n{ch1}");
        assert!(!ch1.contains("]]>"), "{ch1}");
        // `[[02-旧桥|那座桥]]` → 指向 ch02.xhtml 的包内链接，显示别名
        assert!(ch1.contains("href=\"ch02.xhtml\">那座桥</a>"), "{ch1}");
        assert!(!ch1.contains("[[02-旧桥"), "{ch1}");
        // 脚注/任务框这类 input 也自闭合；表格正常保留
        let ch2 = es
            .iter()
            .find(|(n, _, _)| n == "OEBPS/text/ch02.xhtml")
            .map(|(_, d, _)| String::from_utf8(d.clone()).unwrap())
            .unwrap();
        assert!(ch2.contains("href=\"ch01.xhtml\">01-山雾</a>"), "{ch2}");
        assert!(ch2.contains("<table>"), "{ch2}");
    }

    #[test]
    fn missing_image_is_dropped_and_broken_wiki_stays_visible() {
        let mut book = Book::new("t");
        book.push_chapter(
            "一",
            "01.md",
            "![缺图](./nope.png)\n\n![行内](./no.png) 文字\n\n见 [[不存在]]。\n",
        );
        let bundle = build(&book);
        let es = entries(&bundle.files[0].1);
        let ch = es
            .iter()
            .find(|(n, _, _)| n == "OEBPS/text/ch01.xhtml")
            .map(|(_, d, _)| String::from_utf8(d.clone()).unwrap())
            .unwrap();
        assert!(!ch.contains("<img"), "缺图不能留悬空 img\n{ch}");
        assert!(ch.contains("[图片：缺图]"), "{ch}");
        assert!(ch.contains("[[不存在]]"), "{ch}");
        // 警告来自 check：build() 本身不拼 warnings（build_bundle 统一拼）
        let all = super::super::build_bundle(super::super::Target::Epub, &book);
        assert!(
            all.warnings.iter().any(|w| w.contains("缺图")),
            "{:?}",
            all.warnings
        );
        assert!(
            all.warnings.iter().any(|w| w.contains("断链")),
            "{:?}",
            all.warnings
        );
    }

    #[test]
    fn empty_book_still_yields_valid_spine_and_one_chapter() {
        let book = Book::new("无章节");
        let bundle = build(&book);
        let es = entries(&bundle.files[0].1);
        let opf = es
            .iter()
            .find(|(n, _, _)| n == "OEBPS/content.opf")
            .map(|(_, d, _)| String::from_utf8(d.clone()).unwrap())
            .unwrap();
        assert_eq!(opf.matches("<itemref").count(), 1, "{opf}");
        assert!(es.iter().any(|(n, _, _)| n == "OEBPS/text/ch01.xhtml"));
    }

    #[test]
    fn file_name_sanitizes_and_keeps_chinese() {
        assert_eq!(safe_stem("仙坪谷"), "仙坪谷");
        assert_eq!(safe_stem("a/b:c"), "a-b-c");
        assert_eq!(safe_stem("   "), "book");
    }

    #[test]
    fn utc_timestamp_formats_known_instants() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
