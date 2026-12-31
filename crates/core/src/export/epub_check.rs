//! EPUB 出包自检：把 epubcheck 会判致命的几类问题在自己这边先过一遍，不引外部工具。
//!
//! 覆盖结构（mimetype / container / opf）、清单一致性（manifest 与包内文件互相对齐）、
//! spine 引用、站内相对引用可达、XHTML 良构。检查对象是真正压出来的字节，
//! 所以它和出包口径不会漂移。

use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::path::Path;

use super::check::{Issue, IssueKind};
use super::{Book, Target, build_bundle};
use zip::CompressionMethod;

fn issue(what: impl Into<String>) -> Issue {
    Issue {
        kind: IssueKind::EpubRule,
        chapter: None,
        target: what.into(),
    }
}

/// 整本书按 EPUB 打包后自检；没问题返回空列表。
pub fn epub_selfcheck(book: &Book) -> Vec<Issue> {
    let bundle = build_bundle(Target::Epub, book);
    let Some((_, bytes)) = bundle.files.first() else {
        return vec![issue("没有产出文件")];
    };
    if bytes.is_empty() {
        return vec![issue("打包失败，产物为空")];
    }
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes.clone())) {
        Ok(a) => a,
        Err(e) => return vec![issue(format!("zip 打不开：{e}"))],
    };

    let mut entries: Vec<(String, CompressionMethod, Vec<u8>)> = Vec::new();
    for i in 0..archive.len() {
        let Ok(mut f) = archive.by_index(i) else {
            continue;
        };
        let name = match f.name() {
            Ok(n) => n.to_string(),
            Err(_) => continue,
        };
        let method = f.compression();
        let mut data = Vec::new();
        let _ = f.read_to_end(&mut data);
        entries.push((name, method, data));
    }
    let mut issues = Vec::new();

    // 1) mimetype：第一条、不压缩、内容精确
    match entries.first() {
        Some((name, method, data)) if name == "mimetype" => {
            if *method != CompressionMethod::Stored {
                issues.push(issue("mimetype 必须不压缩"));
            }
            if data != b"application/epub+zip" {
                issues.push(issue("mimetype 内容不是 application/epub+zip"));
            }
        }
        _ => issues.push(issue("第一个条目必须是 mimetype")),
    }

    let text_of = |path: &str| -> Option<String> {
        entries
            .iter()
            .find(|(n, _, _)| n == path)
            .map(|(_, _, d)| String::from_utf8_lossy(d).to_string())
    };
    let names: HashSet<&str> = entries.iter().map(|(n, _, _)| n.as_str()).collect();

    // 2) container.xml 指向的 opf 必须存在
    let Some(container) = text_of("META-INF/container.xml") else {
        issues.push(issue("缺 META-INF/container.xml"));
        return issues;
    };
    let opf_path = attr_of(&container, "full-path").unwrap_or_default();
    if !names.contains(opf_path.as_str()) {
        issues.push(issue(format!("container.xml 指向的 {opf_path} 不存在")));
        return issues;
    }
    let Some(opf) = text_of(&opf_path) else {
        return issues;
    };
    let opf_dir = Path::new(&opf_path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    // 3) 元数据三件套
    for (tag, what) in [
        ("dc:title", "书名"),
        ("dc:language", "语言"),
        ("dc:identifier", "标识"),
    ] {
        let open = format!("<{tag}");
        match opf.find(&open) {
            Some(i) => {
                let close = format!("</{tag}>");
                let body = &opf[i..];
                let inner = body
                    .find('>')
                    .and_then(|j| body[j + 1..].find(&close).map(|k| &body[j + 1..j + 1 + k]))
                    .unwrap_or("");
                if inner.trim().is_empty() {
                    issues.push(issue(format!("{what}（{tag}）为空")));
                }
            }
            None => issues.push(issue(format!("缺 {what}（{tag}）"))),
        }
    }

    // 4) manifest：每个 href 都在包里；OEBPS 下每个文件都被声明
    let (ids, hrefs) = manifest_of(&opf);
    for h in &hrefs {
        let full = join(&opf_dir, h);
        if !names.contains(full.as_str()) {
            issues.push(issue(format!("manifest 声明的 {h} 不在包里")));
        }
    }
    for (name, _, _) in &entries {
        if !name.starts_with("OEBPS/") || name == &opf_path {
            continue;
        }
        let rel = &name[opf_dir.len().min(name.len())..];
        let rel = rel.trim_start_matches('/');
        if !hrefs.iter().any(|h| h == rel) {
            issues.push(issue(format!("{name} 没有在 manifest 里声明")));
        }
    }

    // 5) spine 的 idref 必须在 manifest 里
    for idref in attr_values(&opf, "itemref", "idref") {
        if !ids.contains(&idref) {
            issues.push(issue(format!("spine 引用了不存在的 id：{idref}")));
        }
    }

    // 6) 每个 XHTML：良构 + 站内引用可达
    for (name, _, data) in &entries {
        if !name.ends_with(".xhtml") {
            continue;
        }
        let text = String::from_utf8_lossy(data).to_string();
        if !text.contains("xmlns=\"http://www.w3.org/1999/xhtml\"") {
            issues.push(issue(format!("{name} 缺 xhtml 命名空间")));
        }
        if let Err(e) = xml_wellformed(&text) {
            issues.push(issue(format!("{name} 不良构：{e}")));
        }
        let base = Path::new(name).parent().map(|p| p.to_path_buf());
        for (attr, val) in attr_pairs(&text, &["href", "src"]) {
            if val.starts_with("http:")
                || val.starts_with("https:")
                || val.starts_with("data:")
                || val.starts_with('#')
                || val.starts_with("mailto:")
            {
                continue;
            }
            let target = join_rel(base.as_deref(), &val);
            if !names.contains(target.as_str()) {
                issues.push(issue(format!(
                    "{name} 的 {attr}=\"{val}\" 指向包里没有的文件"
                )));
            }
        }
    }

    issues
}

fn join(dir: &str, rel: &str) -> String {
    if dir.is_empty() {
        rel.to_string()
    } else {
        format!("{dir}/{rel}")
    }
}

/// 相对引用按所在目录解析，`..` 往回退一级
fn join_rel(base: Option<&Path>, rel: &str) -> String {
    let rel = rel.split('#').next().unwrap_or(rel);
    let mut parts: Vec<String> = base
        .map(|b| {
            b.components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s.to_string()),
        }
    }
    parts.join("/")
}

fn manifest_of(opf: &str) -> (HashSet<String>, Vec<String>) {
    let mut ids = HashSet::new();
    let mut hrefs = Vec::new();
    let Some(start) = opf.find("<manifest") else {
        return (ids, hrefs);
    };
    let body = &opf[start..];
    let end = body.find("</manifest>").unwrap_or(body.len());
    for item in body[..end].split("<item ") {
        if let Some(id) = attr_in(item, "id") {
            ids.insert(id);
        }
        if let Some(href) = attr_in(item, "href") {
            hrefs.push(href);
        }
    }
    (ids, hrefs)
}

fn attr_in(frag: &str, name: &str) -> Option<String> {
    let tag_end = frag.find('>')?;
    attr_of(&frag[..tag_end], name)
}

fn attr_of(frag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let i = frag.find(&key)?;
    let rest = &frag[i + key.len()..];
    rest.find('"').map(|j| rest[..j].to_string())
}

fn attr_values(xml: &str, tag: &str, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in xml.split(&format!("<{tag} ")).skip(1) {
        if let Some(v) = attr_in(part, name) {
            out.push(v);
        }
    }
    out
}

fn attr_pairs(xml: &str, names: &[&str]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for name in names {
        let mut rest = xml;
        let key = format!("{name}=\"");
        while let Some(i) = rest.find(&key) {
            let after = &rest[i + key.len()..];
            let Some(j) = after.find('"') else { break };
            out.push((name.to_string(), after[..j].to_string()));
            rest = &after[j + 1..];
        }
    }
    out
}

/// XHTML 良构的窄检查：标签成对、空元素自闭合。属性引号与实体由生成端保证。
fn xml_wellformed(s: &str) -> Result<(), String> {
    let mut stack: Vec<String> = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        rest = &rest[i..];
        if rest.starts_with("<?") || rest.starts_with("<!") {
            let Some(j) = rest.find('>') else {
                return Err("未闭合的声明".to_string());
            };
            rest = &rest[j + 1..];
            continue;
        }
        let Some(j) = rest.find('>') else {
            return Err("标签没有闭合的 `>`".to_string());
        };
        let tag = &rest[1..j];
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim();
            match stack.pop() {
                Some(open) if open == name => {}
                Some(open) => return Err(format!("</{name}> 与 <{open}> 不配对")),
                None => return Err(format!("多出来的 </{name}>")),
            }
        } else if !tag.ends_with('/') {
            let name = tag
                .split([' ', '\t', '\r', '\n'])
                .next()
                .unwrap_or("")
                .to_string();
            stack.push(name);
        }
        rest = &rest[j + 1..];
    }
    match stack.pop() {
        Some(open) => Err(format!("<{open}> 没有闭合")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        let mut b = Book::new("仙坪谷").with_author("作者");
        b.push_chapter(
            "第一章",
            "01.md",
            "# 第一章\n\n见 [[第二章]]，图 ![插图](./images/a.png)。\n\n- 列表\n\n---\n",
        );
        b.push_chapter("第二章", "02.md", "正文 `代码` 与 $x^2$\n");
        b.push_image("./images/a.png", b"\x89PNG fake".to_vec());
        b
    }

    #[test]
    fn clean_book_passes_selfcheck() {
        let issues = epub_selfcheck(&book());
        assert!(
            issues.is_empty(),
            "{:?}",
            issues.iter().map(|i| i.message()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn wellformed_rejects_unclosed_and_mismatched() {
        assert!(xml_wellformed("<a><b/></a>").is_ok());
        assert!(xml_wellformed("<a><b></a>").is_err());
        assert!(xml_wellformed("<a>").is_err());
        assert!(xml_wellformed("<a></a></a>").is_err());
    }

    #[test]
    fn relative_reference_resolution() {
        assert_eq!(
            join_rel(Some(Path::new("OEBPS/text")), "../images/a.png"),
            "OEBPS/images/a.png"
        );
        assert_eq!(
            join_rel(Some(Path::new("OEBPS")), "nav.xhtml"),
            "OEBPS/nav.xhtml"
        );
        assert_eq!(join_rel(None, "x.xhtml"), "x.xhtml");
    }

    #[test]
    fn manifest_and_attr_helpers() {
        let opf = "<manifest><item id=\"a\" href=\"x.xhtml\"/></manifest><spine><itemref idref=\"a\"/></spine>";
        let (ids, hrefs) = manifest_of(opf);
        assert!(ids.contains("a"));
        assert_eq!(hrefs, vec!["x.xhtml".to_string()]);
        assert_eq!(attr_values(opf, "itemref", "idref"), vec!["a".to_string()]);
    }
}
