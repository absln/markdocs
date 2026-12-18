//! 把外来文档转成 Markdown：HTML / Word(.docx) / PDF。
//!
//! 设计取舍：
//! - **不是"完美转换器"**。Word 的排版能力远超 Markdown，任何转换都要丢东西；
//!   这里的目标是"打开就能改"，保留结构（标题层级、段落、列表、表格、粗斜体、
//!   代码块、图片），丢掉的是字体、字号、颜色、页边距这些 Markdown 表达不了的东西。
//! - **HTML 与 DOCX 走自研解析**，只依赖 `zip` 解压和 `pdf-extract` 抽 PDF 文本层。
//! - 转换结果是**纯文本 + 资源清单**，不碰文件系统：图片以 `Vec<(相对路径, 字节)>`
//!   交回给调用方写盘，这样整块逻辑可以单测。

use std::path::{Path, PathBuf};

/// 转换结果：Markdown 正文 + 需要落盘的资源（相对路径, 内容）。
pub struct Imported {
    pub markdown: String,
    pub assets: Vec<(String, Vec<u8>)>,
    /// 给状态栏用的一句话说明
    pub note: String,
}

/// 受支持的源文档类型。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SourceKind {
    Markdown,
    Html,
    Docx,
    Pdf,
}

impl SourceKind {
    pub fn of_path(path: &Path) -> SourceKind {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "html" | "htm" | "xhtml" => SourceKind::Html,
            "docx" => SourceKind::Docx,
            "pdf" => SourceKind::Pdf,
            _ => SourceKind::Markdown,
        }
    }
}

/// 导入后的落盘目标：同一目录、同名、扩展名换成 `.md`。
///
/// `D:\doc\报告.docx` → `D:\doc\报告.md`；已经是 `.md` 时原样返回。
pub fn target_path(path: &Path) -> PathBuf {
    if SourceKind::of_path(path) == SourceKind::Markdown {
        return path.to_path_buf();
    }
    path.with_extension("md")
}

/// 按扩展名读文件并转换。已经是 Markdown 的文件直接原样返回。
pub fn from_path(path: &Path) -> Result<Imported, String> {
    let kind = SourceKind::of_path(path);
    if kind == SourceKind::Markdown {
        let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
        return Ok(Imported {
            markdown: text,
            assets: Vec::new(),
            note: String::new(),
        });
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读取失败：{e}"))?;
    from_bytes(kind, &bytes, path)
}

/// 转换入口。`path` 只用来取文件名（决定图片资源的目录名与提示文案）。
pub fn from_bytes(kind: SourceKind, bytes: &[u8], path: &Path) -> Result<Imported, String> {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "document".to_string());
    match kind {
        SourceKind::Markdown => Ok(Imported {
            markdown: String::from_utf8_lossy(bytes).to_string(),
            assets: Vec::new(),
            note: String::new(),
        }),
        SourceKind::Html => {
            let html = decode_html_bytes(bytes);
            let markdown = html_to_md(&html, &stem);
            Ok(Imported {
                markdown,
                assets: Vec::new(),
                note: format!("已从 HTML 导入「{stem}.html」"),
            })
        }
        SourceKind::Docx => docx_to_md(bytes, &stem),
        SourceKind::Pdf => {
            let text = pdf_extract::extract_text_from_mem(bytes)
                .map_err(|e| format!("PDF 解析失败：{e}"))?;
            Ok(Imported {
                markdown: pdf_text_to_md(&text),
                assets: Vec::new(),
                note: format!("已从 PDF 提取文本（{} 字）", text.chars().count()),
            })
        }
    }
}

fn decode_html_bytes(bytes: &[u8]) -> String {
    // 先按 UTF-8 试；失败再按 GB18030 兜底（国内网页常见）。
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            // 极简 GBK 兜底：中文区间按 GB18030 没法手写，退化成替换字符，
            // 至少不 panic，也不丢 ASCII 结构。
            String::from_utf8_lossy(bytes).to_string()
        }
    }
}

// ───────────────────────────── HTML ─────────────────────────────

#[derive(Debug)]
enum Tok {
    Text(String),
    Start {
        name: String,
        attrs: Vec<(String, String)>,
        self_close: bool,
    },
    End(String),
}

fn tokenize_html(html: &str) -> Vec<Tok> {
    let b: Vec<char> = html.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    let mut text = String::new();
    while i < b.len() {
        if b[i] != '<' {
            text.push(b[i]);
            i += 1;
            continue;
        }
        // 注释
        if b[i..].starts_with(&['<', '!', '-', '-']) {
            let mut j = i + 4;
            while j + 2 < b.len() && !(b[j] == '-' && b[j + 1] == '-' && b[j + 2] == '>') {
                j += 1;
            }
            i = (j + 3).min(b.len());
            continue;
        }
        // DOCTYPE / 其他 <! ... >
        if i + 1 < b.len() && b[i + 1] == '!' {
            let mut j = i;
            while j < b.len() && b[j] != '>' {
                j += 1;
            }
            i = (j + 1).min(b.len());
            continue;
        }
        if i + 1 < b.len() && b[i + 1] == '/' {
            let mut j = i + 2;
            let mut name = String::new();
            while j < b.len() && b[j] != '>' {
                name.push(b[j]);
                j += 1;
            }
            flush_text(&mut text, &mut out);
            out.push(Tok::End(name.trim().to_ascii_lowercase()));
            i = (j + 1).min(b.len());
            continue;
        }
        // 开始标签
        let mut j = i + 1;
        let mut raw = String::new();
        let mut quote: Option<char> = None;
        while j < b.len() {
            let c = b[j];
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
            } else if c == '"' || c == '\'' {
                quote = Some(c);
            } else if c == '>' {
                break;
            }
            raw.push(c);
            j += 1;
        }
        i = (j + 1).min(b.len());
        let self_close = raw.trim_end().ends_with('/');
        let raw = raw.trim_end().trim_end_matches('/').to_string();
        let name_end = raw.find(|c: char| c.is_whitespace()).unwrap_or(raw.len());
        let name = raw[..name_end].trim().to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        let attrs = parse_attrs(&raw[name_end..]);
        flush_text(&mut text, &mut out);
        // script / style 整段丢弃
        if !self_close && (name == "script" || name == "style" || name == "head" || name == "title")
        {
            let close = format!("</{name}");
            let rest: String = b[j..].iter().collect();
            let lower = rest.to_ascii_lowercase();
            i = match lower.find(&close) {
                Some(k) => {
                    let mut m = j + k;
                    while m < b.len() && b[m] != '>' {
                        m += 1;
                    }
                    (m + 1).min(b.len())
                }
                None => b.len(),
            };
            continue;
        }
        out.push(Tok::Start {
            name,
            attrs,
            self_close,
        });
    }
    flush_text(&mut text, &mut out);
    out
}

fn flush_text(buf: &mut String, out: &mut Vec<Tok>) {
    if !buf.is_empty() {
        out.push(Tok::Text(decode_entities(buf)));
        buf.clear();
    }
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        while i < b.len() && b[i].is_whitespace() {
            i += 1;
        }
        let mut name = String::new();
        while i < b.len() && !b[i].is_whitespace() && b[i] != '=' {
            // 属性名大小写敏感：Word 用 w:abstractNumId、r:embed 这种驼峰，
            // 一旦小写化就再也查不到了
            name.push(b[i]);
            i += 1;
        }
        while i < b.len() && b[i].is_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < b.len() && b[i] == '=' {
            i += 1;
            while i < b.len() && b[i].is_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == '"' || b[i] == '\'') {
                let q = b[i];
                i += 1;
                while i < b.len() && b[i] != q {
                    val.push(b[i]);
                    i += 1;
                }
                i += 1;
            } else {
                while i < b.len() && !b[i].is_whitespace() {
                    val.push(b[i]);
                    i += 1;
                }
            }
        }
        if !name.is_empty() {
            out.push((name, val));
        }
    }
    out
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '&' {
            if let Some(semi) = b[i..].iter().position(|&c| c == ';').map(|k| i + k) {
                let name: String = b[i + 1..semi].iter().collect();
                let repl = match name.as_str() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    "mdash" => Some('—'),
                    "ndash" => Some('–'),
                    "hellip" => Some('…'),
                    "ldquo" => Some('“'),
                    "rdquo" => Some('”'),
                    "lsquo" => Some('‘'),
                    "rsquo" => Some('’'),
                    _ => {
                        if let Some(num) = name.strip_prefix('#') {
                            let v = if let Some(hex) =
                                num.strip_prefix('x').or(num.strip_prefix('X'))
                            {
                                u32::from_str_radix(hex, 16).ok()
                            } else {
                                num.parse::<u32>().ok()
                            };
                            v.and_then(char::from_u32)
                        } else {
                            None
                        }
                    }
                };
                if let Some(c) = repl {
                    out.push(c);
                    i = semi + 1;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

const BLOCK_TAGS: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "aside",
    "nav",
    "figure",
    "figcaption",
    "dl",
    "dt",
    "dd",
    "address",
    "center",
    "form",
];

struct HtmlMd {
    out: String,
    line: String,
    heading: Option<usize>,
    quote: usize,
    lists: Vec<char>, // 'u' | 'o'
    li_counter: Vec<usize>,
    in_li: bool,
    in_pre: bool,
    pre_lang: String,
    pre_buf: String,
    link: Option<String>,
    table: Option<Vec<Vec<String>>>,
    row: Vec<String>,
    cell: String,
    in_cell: bool,
    pending_space: bool,
}

impl HtmlMd {
    fn new() -> Self {
        HtmlMd {
            out: String::new(),
            line: String::new(),
            heading: None,
            quote: 0,
            lists: Vec::new(),
            li_counter: Vec::new(),
            in_li: false,
            in_pre: false,
            pre_lang: String::new(),
            pre_buf: String::new(),
            link: None,
            table: None,
            row: Vec::new(),
            cell: String::new(),
            in_cell: false,
            pending_space: false,
        }
    }

    fn push_text(&mut self, s: &str) {
        if self.in_pre {
            self.pre_buf.push_str(s);
            return;
        }
        for c in s.chars() {
            if c.is_whitespace() {
                if !self.line.is_empty() {
                    self.pending_space = true;
                }
                continue;
            }
            if self.pending_space {
                self.line.push(' ');
                self.pending_space = false;
            }
            self.line.push(c);
        }
    }

    fn push_raw(&mut self, s: &str) {
        if self.pending_space && !self.line.is_empty() {
            self.line.push(' ');
        }
        self.pending_space = false;
        self.line.push_str(s);
    }

    fn flush(&mut self) {
        // 列表项靠前导空格表层级，不能 trim_start
        let t = if self.in_li {
            self.line.trim_end().to_string()
        } else {
            self.line.trim().to_string()
        };
        self.line.clear();
        self.pending_space = false;
        if t.is_empty() {
            return;
        }
        if self.table.is_some() {
            // 表格里：段落文本并进当前单元格
            if !self.cell.is_empty() {
                self.cell.push(' ');
            }
            self.cell.push_str(&t);
            return;
        }
        let mut s = String::new();
        if let Some(h) = self.heading {
            s.push_str(&"#".repeat(h));
            s.push(' ');
        }
        if self.quote > 0 {
            s.push_str(&"> ".repeat(self.quote));
        }
        s.push_str(&t);
        self.out.push_str(&s);
        // 列表项之间只换一行，否则每个 "- 甲" 之间都空一行，列表会散开
        if self.in_li {
            self.out.push('\n');
        } else {
            self.out.push_str("\n\n");
        }
    }

    fn finish(mut self) -> String {
        self.flush();
        collapse_blank_lines(&self.out)
    }
}

/// 折叠 3 个以上连续换行，并去掉结尾多余空行。
fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blanks = 0;
    for line in s.lines() {
        if line.trim().is_empty() {
            blanks += 1;
            if blanks > 1 {
                continue;
            }
        } else {
            blanks = 0;
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out.trim_end().to_string() + "\n"
}

pub fn html_to_md(html: &str, _stem: &str) -> String {
    let toks = tokenize_html(html);
    let mut st = HtmlMd::new();
    for tok in toks {
        match tok {
            Tok::Text(t) => st.push_text(&t),
            Tok::Start {
                name,
                attrs,
                self_close,
            } => {
                let attr = |k: &str| {
                    attrs
                        .iter()
                        .find(|(n, _)| n.eq_ignore_ascii_case(k))
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default()
                };
                match name.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        st.flush();
                        st.heading = Some(name[1..].parse().unwrap_or(1));
                    }
                    "p" | "pre" | "blockquote" | "ul" | "ol" | "table" | "hr" => {
                        st.flush();
                        match name.as_str() {
                            "pre" => {
                                st.in_pre = true;
                                st.pre_lang = lang_from_class(&attr("class"));
                            }
                            "blockquote" => st.quote += 1,
                            "ul" => {
                                st.lists.push('u');
                                st.li_counter.push(0);
                            }
                            "ol" => {
                                st.lists.push('o');
                                st.li_counter.push(0);
                            }
                            "table" => st.table = Some(Vec::new()),
                            "hr" => {
                                if !self_close {
                                    // <hr> 在 HTML 里通常自闭合；万一有 </hr> 也不影响
                                }
                                st.out.push_str("---\n\n");
                            }
                            _ => {}
                        }
                    }
                    "li" => {
                        st.flush();
                        let level = st.lists.len().saturating_sub(1);
                        let indent = "  ".repeat(level);
                        let marker = match st.lists.last() {
                            Some('o') => {
                                if let Some(c) = st.li_counter.last_mut() {
                                    *c += 1;
                                    format!("{}. ", c)
                                } else {
                                    "1. ".to_string()
                                }
                            }
                            _ => "- ".to_string(),
                        };
                        st.line.push_str(&format!("{indent}{marker}"));
                        st.in_li = true;
                    }
                    "br" => {
                        if st.in_pre {
                            st.pre_buf.push('\n');
                        } else {
                            st.flush();
                        }
                    }
                    "strong" | "b" => st.push_raw("**"),
                    "em" | "i" => st.push_raw("*"),
                    "del" | "s" | "strike" => st.push_raw("~~"),
                    "code" => {
                        if !st.in_pre {
                            st.push_raw("`")
                        }
                    }
                    "a" => {
                        let href = attr("href");
                        if href.is_empty() {
                            st.link = None;
                        } else {
                            st.link = Some(href);
                            st.push_raw("[");
                        }
                    }
                    "img" => {
                        let src = attr("src");
                        let alt = attr("alt");
                        if !src.is_empty() {
                            st.push_raw(&format!("![{alt}]({src})"));
                        }
                    }
                    "tr" => {
                        st.row.clear();
                    }
                    "td" | "th" => {
                        st.cell.clear();
                        st.in_cell = true;
                    }
                    _ => {
                        if BLOCK_TAGS.contains(&name.as_str()) {
                            st.flush();
                        }
                    }
                }
            }
            Tok::End(name) => match name.as_str() {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    st.flush();
                    st.heading = None;
                }
                "p" | "li" => {
                    st.flush();
                    st.in_li = false;
                }
                "pre" => {
                    st.flush();
                    let code = st.pre_buf.trim_matches('\n').to_string();
                    st.pre_buf.clear();
                    st.out.push_str("```");
                    st.out.push_str(&st.pre_lang);
                    st.out.push('\n');
                    st.out.push_str(&code);
                    st.out.push_str("\n```\n\n");
                    st.in_pre = false;
                    st.pre_lang.clear();
                }
                "blockquote" => {
                    st.flush();
                    st.quote = st.quote.saturating_sub(1);
                }
                "ul" | "ol" => {
                    st.flush();
                    st.lists.pop();
                    st.li_counter.pop();
                    // 列表后面必须空一行，否则下一段会被当成最后一项的续行
                    if !st.out.ends_with("\n\n") {
                        st.out.push('\n');
                    }
                }
                "strong" | "b" => st.push_raw("**"),
                "em" | "i" => st.push_raw("*"),
                "del" | "s" | "strike" => st.push_raw("~~"),
                "code" => {
                    if !st.in_pre {
                        st.push_raw("`")
                    }
                }
                "a" => {
                    if let Some(href) = st.link.take() {
                        let close = format!("]({href})");
                        st.push_raw(&close);
                    }
                }
                "td" | "th" => {
                    // 单元格文本可能还在 line 里（没遇到块级标签），先并进来
                    let tail = st.line.trim().to_string();
                    st.line.clear();
                    st.pending_space = false;
                    if !tail.is_empty() {
                        if !st.cell.is_empty() {
                            st.cell.push(' ');
                        }
                        st.cell.push_str(&tail);
                    }
                    let c = st.cell.trim().to_string();
                    st.row.push(c);
                    st.cell.clear();
                    st.in_cell = false;
                }
                "tr" => {
                    st.line.clear();
                    let row = std::mem::take(&mut st.row);
                    if let Some(tbl) = &mut st.table {
                        tbl.push(row);
                    }
                }
                "table" => {
                    st.line.clear();
                    if let Some(tbl) = st.table.take() {
                        st.out.push_str(&render_table(&tbl));
                    }
                }
                "div" | "section" | "article" | "dd" | "dt" | "figcaption" => st.flush(),
                _ => {}
            },
        }
    }
    st.finish()
}

fn lang_from_class(class: &str) -> String {
    for part in class.split_whitespace() {
        if let Some(l) = part
            .strip_prefix("language-")
            .or(part.strip_prefix("lang-"))
        {
            return l.to_string();
        }
    }
    String::new()
}

fn render_table(rows: &[Vec<String>]) -> String {
    let rows: Vec<&Vec<String>> = rows.iter().filter(|r| !r.is_empty()).collect();
    if rows.is_empty() {
        return String::new();
    }
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let mut s = String::new();
    let cell = |r: &Vec<String>, i: usize| -> String {
        r.get(i)
            .map(|c| c.replace('|', "\\|").replace('\n', " "))
            .unwrap_or_default()
    };
    for (ri, r) in rows.iter().enumerate() {
        s.push('|');
        for i in 0..cols {
            s.push(' ');
            s.push_str(&cell(r, i));
            s.push_str(" |");
        }
        s.push('\n');
        if ri == 0 {
            s.push('|');
            for _ in 0..cols {
                s.push_str(" --- |");
            }
            s.push('\n');
        }
    }
    s.push('\n');
    s
}

// ───────────────────────────── DOCX ─────────────────────────────

fn docx_to_md(bytes: &[u8], stem: &str) -> Result<Imported, String> {
    use std::io::Read;
    let reader = std::io::Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(reader)
        .map_err(|e| format!("不是有效的 docx（zip 解压失败）：{e}"))?;
    if zip.by_name("word/document.xml").is_err() {
        return Err("这个 docx 里没有 word/document.xml，可能不是 Word 文档".to_string());
    }
    let mut doc_xml = String::new();
    zip.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut doc_xml)
        .map_err(|e| format!("读取 document.xml 失败：{e}"))?;
    let rels_xml = {
        let mut s = String::new();
        if zip.by_name("word/_rels/document.xml.rels").is_ok() {
            let _ = zip
                .by_name("word/_rels/document.xml.rels")
                .unwrap()
                .read_to_string(&mut s);
        }
        s
    };
    // 编号定义：区分项目符号和有序编号，否则有序列表会被降级成 "- "
    let numbering = {
        let mut s = String::new();
        if zip.by_name("word/numbering.xml").is_ok() {
            let _ = zip
                .by_name("word/numbering.xml")
                .unwrap()
                .read_to_string(&mut s);
        }
        parse_numbering(&s)
    };
    let mut assets = Vec::new();
    let mut md = docx_markdown(&doc_xml, &rels_xml, stem, &numbering, |target, out| {
        if let Ok(mut f) = zip.by_name(target) {
            let mut buf = Vec::new();
            if f.read_to_end(&mut buf).is_ok() {
                out.push(buf);
                return true;
            }
        }
        false
    });
    // 把 media 清单展开成 (相对路径, 字节)
    let dir = format!("{stem}.assets");
    let taken = std::mem::take(&mut md.1);
    for (name, data) in taken {
        assets.push((format!("{dir}/{name}"), data));
    }
    Ok(Imported {
        markdown: md.0,
        assets,
        note: format!("已从 Word 导入「{stem}.docx」"),
    })
}

/// 返回 (markdown, [(媒体文件名, 字节)])。`media` 回调负责按 zip 内路径取字节。
fn docx_markdown(
    xml: &str,
    rels: &str,
    stem: &str,
    numbering: &std::collections::HashMap<String, Vec<bool>>,
    mut media: impl FnMut(&str, &mut Vec<Vec<u8>>) -> bool,
) -> (String, Vec<(String, Vec<u8>)>) {
    let rel = docx_rels(rels);
    let mut out = String::new();
    let mut rendered_assets: Vec<(String, Vec<u8>)> = Vec::new();
    let mut media_index = 0usize;

    let mut para = String::new();
    let mut style = String::new();
    let mut is_list = false;
    let mut list_level = 0usize;
    let mut bold = false;
    let mut italic = false;
    let mut strike = false;
    let mut in_text = false;
    let mut in_para = false;
    let mut in_tbl = false;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut in_cell = false;
    let mut in_rpr = false;
    // 已经写进段落的行内标记（Word 的每种样式都是 run 级的，可以反复开关，
    // 直接照 run 顺序写 ** 会出现 `**a****b**`，所以要记住当前开着哪些）
    let mut ob = false;
    let mut oi = false;
    let mut os = false;
    let mut num_id: Option<String> = None;
    // 有序列表的计数器：按层级各算各的，回到上层要把下层清零
    let mut counters = [0usize; 9];

    let chars: Vec<char> = xml.chars().collect();
    let mut i = 0usize;

    let flush_para = |out: &mut String,
                      para: &mut String,
                      style: &str,
                      is_list: bool,
                      list_level: usize,
                      num_id: Option<&String>,
                      counters: &mut [usize; 9],
                      rows: &mut Vec<Vec<String>>,
                      row: &mut Vec<String>,
                      cell: &mut String,
                      in_tbl: bool,
                      in_cell: bool| {
        let t = collapse_inline(para);
        para.clear();
        if t.is_empty() {
            return;
        }
        if in_tbl {
            if in_cell {
                if !cell.is_empty() {
                    cell.push(' ');
                }
                cell.push_str(&t);
            } else if !row.is_empty() || !rows.is_empty() {
                row.push(t);
            }
            return;
        }
        let level = heading_level(style);
        let mut s = String::new();
        // 块与块之间必须空一行；列表项之间只隔一行，所以这里要补齐
        if (!is_list || heading_level(style).is_some()) && !out.is_empty() && !out.ends_with("\n\n")
        {
            out.push('\n');
        }
        if let Some(n) = level {
            s.push_str(&"#".repeat(n));
            s.push(' ');
        } else if is_list {
            let lv = list_level.min(8);
            let ordered = num_id
                .and_then(|id| numbering.get(id))
                .and_then(|v| v.get(lv))
                .copied()
                .unwrap_or(false);
            s.push_str(&"  ".repeat(lv));
            if ordered {
                counters[lv] += 1;
                for c in counters.iter_mut().skip(lv + 1) {
                    *c = 0;
                }
                s.push_str(&format!("{}. ", counters[lv]));
            } else {
                s.push_str("- ");
            }
        }
        s.push_str(&t);
        // 列表项之间只隔一行，否则列表会被空行拆成一堆独立段落
        if is_list && heading_level(style).is_none() {
            out.push_str(&s);
            out.push('\n');
        } else {
            out.push_str(&s);
            out.push_str("\n\n");
        }
    };

    while i < chars.len() {
        if chars[i] != '<' {
            if in_text {
                let mut t = String::new();
                while i < chars.len() && chars[i] != '<' {
                    t.push(chars[i]);
                    i += 1;
                }
                let t = decode_entities(&t);
                if in_tbl {
                    // 表格单元格里不做行内样式：Markdown 表格里塞 `**` 很容易把列拆坏
                    if in_cell {
                        cell.push_str(&t);
                    }
                } else {
                    sync_marks(&mut para, bold, italic, strike, &mut ob, &mut oi, &mut os);
                    para.push_str(&t);
                }
                continue;
            }
            i += 1;
            continue;
        }
        // 读一个标签
        let mut j = i + 1;
        let mut raw = String::new();
        let mut quote: Option<char> = None;
        while j < chars.len() {
            let c = chars[j];
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
            } else if c == '"' || c == '\'' {
                quote = Some(c);
            } else if c == '>' {
                break;
            }
            raw.push(c);
            j += 1;
        }
        i = (j + 1).min(chars.len());
        let is_end = raw.starts_with('/');
        let body = raw.trim_start_matches('/');
        let self_close = body.trim_end().ends_with('/');
        let body = body.trim_end().trim_end_matches('/');
        let tag_end = body.find(|c: char| c.is_whitespace()).unwrap_or(body.len());
        let tag = &body[..tag_end];
        let attrs = &body[tag_end..];
        let attr = |k: &str| -> Option<String> {
            for (n, v) in parse_attrs(attrs) {
                if n.eq_ignore_ascii_case(k) {
                    return Some(v);
                }
            }
            None
        };
        match (is_end, tag) {
            (false, "w:p") => {
                if !in_tbl {
                    flush_para(
                        &mut out,
                        &mut para,
                        &style,
                        is_list,
                        list_level,
                        num_id.as_ref(),
                        &mut counters,
                        &mut rows,
                        &mut row,
                        &mut cell,
                        in_tbl,
                        in_cell,
                    );
                }
                in_para = true;
                style.clear();
                is_list = false;
                list_level = 0;
                num_id = None;
            }
            (true, "w:p") => {
                if in_para && !in_tbl {
                    close_marks(&mut para, &mut ob, &mut oi, &mut os);
                    flush_para(
                        &mut out,
                        &mut para,
                        &style,
                        is_list,
                        list_level,
                        num_id.as_ref(),
                        &mut counters,
                        &mut rows,
                        &mut row,
                        &mut cell,
                        in_tbl,
                        in_cell,
                    );
                } else if in_cell {
                    let t = collapse_inline(&para);
                    para.clear();
                    if !t.is_empty() {
                        if !cell.is_empty() {
                            cell.push(' ');
                        }
                        cell.push_str(&t);
                    }
                }
                in_para = false;
            }
            (false, "w:pStyle") => {
                if let Some(v) = attr("w:val") {
                    style = v;
                }
            }
            (false, "w:numPr") => {
                is_list = true;
            }
            (false, "w:numId") => {
                num_id = attr("w:val");
            }
            (false, "w:ilvl") => {
                if let Some(v) = attr("w:val") {
                    list_level = v.parse::<usize>().unwrap_or(0);
                }
            }
            (false, "w:rPr") => in_rpr = true,
            (true, "w:rPr") => in_rpr = false,
            (false, "w:b") | (false, "w:bCs") => {
                let on = attr("w:val")
                    .map(|v| v != "0" && v != "false")
                    .unwrap_or(true);
                if on {
                    bold = true;
                }
            }
            (true, "w:b") | (true, "w:bCs") => bold = false,
            (false, "w:i") | (false, "w:iCs") => {
                let on = attr("w:val")
                    .map(|v| v != "0" && v != "false")
                    .unwrap_or(true);
                if on {
                    italic = true;
                }
            }
            (true, "w:i") | (true, "w:iCs") => italic = false,
            (false, "w:strike") => strike = true,
            (true, "w:strike") => strike = false,
            (false, "w:t") => {
                in_text = true;
            }
            (true, "w:t") => {
                in_text = false;
            }
            (false, "w:r") => {
                // 每个 run 的样式写在 rPr 里（`<w:b/>` 自闭合，没有结束标签），
                // 所以 run 结束时必须复位，否则一个粗体 run 会把后面全带粗
            }
            (true, "w:r") => {
                bold = false;
                italic = false;
                strike = false;
            }
            (false, "w:tab") => {
                if in_cell {
                    cell.push(' ')
                } else {
                    para.push(' ')
                }
            }
            (false, "w:br") => {
                if in_cell {
                    cell.push(' ')
                } else {
                    para.push('\n');
                }
            }
            (false, "w:tbl") => {
                close_marks(&mut para, &mut ob, &mut oi, &mut os);
                flush_para(
                    &mut out,
                    &mut para,
                    &style,
                    is_list,
                    list_level,
                    num_id.as_ref(),
                    &mut counters,
                    &mut rows,
                    &mut row,
                    &mut cell,
                    in_tbl,
                    in_cell,
                );
                in_tbl = true;
                rows.clear();
            }
            (true, "w:tbl") => {
                if !rows.is_empty() {
                    out.push_str(&render_table(&rows));
                }
                rows.clear();
                in_tbl = false;
            }
            (false, "w:tr") => {
                row.clear();
            }
            (true, "w:tr") => {
                if !row.is_empty() {
                    rows.push(std::mem::take(&mut row));
                }
            }
            (false, "w:tc") => {
                in_cell = true;
                cell.clear();
            }
            (true, "w:tc") => {
                row.push(cell.trim().to_string());
                cell.clear();
                in_cell = false;
            }
            (false, "w:drawing") | (false, "w:pict") => {
                // 图片：只处理 drawing 内 blip 的 r:embed
            }
            (false, "a:blip") => {
                if let Some(id) = attr("r:embed") {
                    if let Some(target) = rel.get(&id) {
                        media_index += 1;
                        let ext = Path::new(target)
                            .extension()
                            .map(|e| e.to_string_lossy().to_string())
                            .unwrap_or_else(|| "png".to_string());
                        let name = format!("image{media_index}.{ext}");
                        let mut buf = Vec::new();
                        if media(target, &mut buf) {
                            if let Some(data) = buf.pop() {
                                rendered_assets.push((name.clone(), data));
                                let link = format!("![图片]({stem}.assets/{name})");
                                if in_cell {
                                    cell.push_str(&link);
                                } else {
                                    para.push_str(&link);
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                let _ = in_rpr;
                let _ = self_close;
            }
        }
    }
    if !in_tbl || in_cell {
        close_marks(&mut para, &mut ob, &mut oi, &mut os);
        flush_para(
            &mut out,
            &mut para,
            &style,
            is_list,
            list_level,
            num_id.as_ref(),
            &mut counters,
            &mut rows,
            &mut row,
            &mut cell,
            in_tbl,
            in_cell,
        );
    }
    (collapse_blank_lines(&out), rendered_assets)
}

/// 按当前 run 的样式，把段落里已经开着的行内标记开到/关到正确状态。
fn sync_marks(
    s: &mut String,
    bold: bool,
    italic: bool,
    strike: bool,
    ob: &mut bool,
    oi: &mut bool,
    os: &mut bool,
) {
    if *os && !strike {
        s.push_str("~~");
        *os = false;
    }
    if *oi && !italic {
        s.push('*');
        *oi = false;
    }
    if *ob && !bold {
        s.push_str("**");
        *ob = false;
    }
    if bold && !*ob {
        s.push_str("**");
        *ob = true;
    }
    if italic && !*oi {
        s.push('*');
        *oi = true;
    }
    if strike && !*os {
        s.push_str("~~");
        *os = true;
    }
}

/// 段落收尾：把还开着的标记关掉，顺序与打开相反。
fn close_marks(s: &mut String, ob: &mut bool, oi: &mut bool, os: &mut bool) {
    if *os {
        s.push_str("~~");
        *os = false;
    }
    if *oi {
        s.push('*');
        *oi = false;
    }
    if *ob {
        s.push_str("**");
        *ob = false;
    }
}

fn collapse_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c == '\n' {
            out.push('\n');
            space = false;
            continue;
        }
        if c.is_whitespace() {
            if !out.is_empty() {
                space = true;
            }
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    out.trim().to_string()
}

fn heading_level(style: &str) -> Option<usize> {
    let s = style.to_ascii_lowercase().replace(' ', "");
    if s == "title" {
        return Some(1);
    }
    if let Some(rest) = s.strip_prefix("heading") {
        if let Ok(n) = rest.parse::<usize>() {
            return Some(n.clamp(1, 6));
        }
    }
    // 中文 Word 的样式名也可能直接是「标题 1」
    if let Some(rest) = style.strip_prefix("标题") {
        if let Ok(n) = rest.trim().parse::<usize>() {
            return Some(n.clamp(1, 6));
        }
    }
    None
}

/// numId → 每一层的「是否有序」。Word 把「项目符号」和「编号」都塞在 numbering.xml，
/// 只有 numFmt 能区分：`bullet` 是点，`decimal`/`lowerLetter` 等是真编号。
fn parse_numbering(xml: &str) -> std::collections::HashMap<String, Vec<bool>> {
    let mut abstracts: std::collections::HashMap<String, Vec<bool>> =
        std::collections::HashMap::new();
    let mut nums: Vec<(String, String)> = Vec::new();
    let mut cur_abs: Option<String> = None;
    let mut cur_num: Option<String> = None;
    let mut cur_lvl = 0usize;
    for (tag, attrs, end) in xml_tags(xml) {
        let a = |k: &str| -> Option<String> {
            attrs
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(k))
                .map(|(_, v)| v.clone())
        };
        match (end, tag.as_str()) {
            (false, "w:abstractNum") => {
                if let Some(id) = a("w:abstractNumId") {
                    abstracts
                        .entry(id.clone())
                        .or_insert_with(|| vec![false; 9]);
                    cur_abs = Some(id);
                }
            }
            (true, "w:abstractNum") => cur_abs = None,
            (false, "w:lvl") => {
                cur_lvl = a("w:ilvl")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0)
                    .min(8);
            }
            (false, "w:numFmt") => {
                if let (Some(id), Some(v)) = (&cur_abs, a("w:val")) {
                    if let Some(arr) = abstracts.get_mut(id) {
                        arr[cur_lvl] = v != "bullet" && v != "none";
                    }
                }
            }
            (false, "w:num") => cur_num = a("w:numId"),
            (true, "w:num") => cur_num = None,
            (false, "w:abstractNumId") => {
                if let (Some(nid), Some(abs)) = (&cur_num, a("w:val")) {
                    nums.push((nid.clone(), abs));
                }
            }
            _ => {}
        }
    }
    let mut map = std::collections::HashMap::new();
    for (nid, abs) in nums {
        if let Some(v) = abstracts.get(&abs) {
            map.insert(nid, v.clone());
        }
    }
    map
}

/// 极简标签扫描：只切出 (标签名, 属性, 是否结束标签)，够读 rels / numbering 这种结构简单的 XML。
fn xml_tags(xml: &str) -> Vec<(String, Vec<(String, String)>, bool)> {
    let chars: Vec<char> = xml.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '<' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let mut raw = String::new();
        while j < chars.len() && chars[j] != '>' {
            raw.push(chars[j]);
            j += 1;
        }
        i = (j + 1).min(chars.len());
        let is_end = raw.starts_with('/');
        let body = raw.trim_start_matches('/').trim_end_matches('/').trim();
        let cut = body.find(|c: char| c.is_whitespace()).unwrap_or(body.len());
        let tag = body[..cut].to_string();
        if tag.is_empty() || tag.starts_with('!') || tag.starts_with('?') {
            continue;
        }
        out.push((tag, parse_attrs(&body[cut..]), is_end));
    }
    out
}

fn docx_rels(rels: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let chars: Vec<char> = rels.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            let mut j = i + 1;
            let mut raw = String::new();
            while j < chars.len() && chars[j] != '>' {
                raw.push(chars[j]);
                j += 1;
            }
            i = j + 1;
            if raw.starts_with("Relationship ") {
                let attrs = parse_attrs(&raw["Relationship".len()..]);
                let id = attrs
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case("Id"))
                    .map(|(_, v)| v.clone());
                let mut target = attrs
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case("Target"))
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default();
                if let Some(id) = id {
                    if target.starts_with('/') {
                        target = target.trim_start_matches('/').to_string();
                    } else if !target.starts_with("word/") {
                        target = format!("word/{target}");
                    }
                    map.insert(id, target);
                }
            }
        } else {
            i += 1;
        }
    }
    map
}

// ───────────────────────────── PDF ─────────────────────────────

/// PDF 只能拿到"文本层"，没有字号/样式，所以按文本形态猜结构：
/// 空行分段；短、无句末标点且不像句子的行当标题。
pub fn pdf_text_to_md(text: &str) -> String {
    let mut out = String::new();
    let mut para = String::new();
    let flush = |para: &mut String, out: &mut String| {
        let t = para.trim();
        if t.is_empty() {
            para.clear();
            return;
        }
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        let mut s = String::new();
        if looks_like_heading(t) {
            s.push_str("## ");
        }
        s.push_str(t);
        out.push_str(&s);
        out.push_str("\n\n");
        para.clear();
    };
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() {
            flush(&mut para, &mut out);
            continue;
        }
        // 项目符号：PDF 里常抽成 • ／ · ／ ▪ ／ ○，换成 Markdown 的 "- "；
        // 编号行（`1.`、`1）`）规整成 `1. `，并且独立成段，别跟下一行粘一起
        if let Some((marker, body)) = pdf_list_item(l) {
            flush(&mut para, &mut out);
            out.push_str(&marker);
            out.push(' ');
            out.push_str(&body);
            out.push('\n');
            continue;
        }
        if !para.is_empty() {
            let prev = para.chars().last().unwrap_or(' ');
            let next = l.chars().next().unwrap_or(' ');
            // 中文之间不插空格，英文/数字之间插
            let need_space = prev.is_ascii_alphanumeric()
                && (next.is_ascii_alphanumeric() || matches!(next, '"' | '\'' | '('))
                || matches!(prev, ',' | ';' | ':' | '.') && next.is_ascii_alphanumeric();
            if need_space {
                para.push(' ');
            }
        }
        para.push_str(l);
    }
    flush(&mut para, &mut out);
    collapse_blank_lines(&out)
}

/// 行首是项目符号或编号时返回 (标记, 内容)。
fn pdf_list_item(l: &str) -> Option<(String, String)> {
    let first = l.chars().next()?;
    if matches!(first, '•' | '·' | '▪' | '◦' | '○' | '●' | '‣') {
        let rest = l[first.len_utf8()..].trim_start();
        return if rest.is_empty() {
            None
        } else {
            Some(("-".to_string(), rest.to_string()))
        };
    }
    let digits: String = l.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let rest = &l[digits.len()..];
    let mut cs = rest.chars();
    let sep = cs.next()?;
    if !matches!(sep, '.' | ')' | '、' | '．') {
        return None;
    }
    let body = cs.as_str().trim_start();
    // `2024.12 发布` 这种不是编号：编号后面要有空格，或有正文
    if body.is_empty() || !rest[sep.len_utf8()..].starts_with(|c: char| c.is_whitespace()) {
        return None;
    }
    Some((format!("{digits}."), body.to_string()))
}

fn looks_like_heading(t: &str) -> bool {
    let n = t.chars().count();
    if n == 0 || n > 26 {
        return false;
    }
    if t.ends_with([
        '。', '．', '.', '!', '！', '?', '？', '：', ':', '；', ';', '，', ',',
    ]) {
        return false;
    }
    if t.contains('，') || t.contains(',') {
        return false;
    }
    // 列表编号、表格列（多空格）、竖线表格：都不是标题
    if t.contains("  ") || t.contains('|') || t.contains('\t') {
        return false;
    }
    let numbered = t
        .split_once(['.', '、', ')', '）'])
        .map(|(head, _)| !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false);
    if numbered {
        return false;
    }
    // 必须含有中文或字母，不能是纯数字/符号（多半是页码）
    t.chars().any(|c| c.is_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_basic() {
        let html = r#"<html><head><title>x</title><style>p{}</style></head>
        <body>
          <h1>标题</h1>
          <p>一段 <strong>粗</strong> 与 <em>斜</em> 和 <code>code</code>。</p>
          <ul><li>甲</li><li>乙</li></ul>
          <pre class="language-rust"><code>fn main() {}</code></pre>
          <table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>
          <blockquote>引用</blockquote>
          <p>链接 <a href="https://x.com">站点</a> 结束</p>
        </body></html>"#;
        let md = html_to_md(html, "x");
        assert!(md.contains("# 标题"), "{md}");
        assert!(md.contains("一段 **粗** 与 *斜* 和 `code`。"), "{md}");
        assert!(md.contains("- 甲"), "{md}");
        assert!(md.contains("- 乙"), "{md}");
        assert!(md.contains("```rust\nfn main() {}\n```"), "{md}");
        assert!(md.contains("| A | B |"), "{md}");
        assert!(md.contains("| 1 | 2 |"), "{md}");
        assert!(md.contains("> 引用"), "{md}");
        assert!(md.contains("[站点](https://x.com)"), "{md}");
        assert!(!md.contains("<h1>"), "{md}");
    }

    #[test]
    fn html_entities_and_nesting() {
        let html =
            "<div><h2>A &amp; B</h2><ol><li>one</li><li>two<ul><li>sub</li></ul></li></ol></div>";
        let md = html_to_md(html, "x");
        assert!(md.contains("## A & B"), "{md}");
        assert!(md.contains("1. one"), "{md}");
        assert!(md.contains("2. two"), "{md}");
        assert!(md.contains("  - sub"), "{md}");
    }

    #[test]
    fn html_img_and_hr() {
        let md = html_to_md("<p>a</p><hr><p><img src=\"a.png\" alt=\"图\"></p>", "x");
        assert!(md.contains("---"), "{md}");
        assert!(md.contains("![图](a.png)"), "{md}");
    }

    #[test]
    fn docx_basic() {
        let xml = r#"<w:document><w:body>
        <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>第一章</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>粗体</w:t></w:r><w:r><w:t xml:space="preserve"> 正文</w:t></w:r></w:p>
        <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>列表项</w:t></w:r></w:p>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>H1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>H2</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        </w:body></w:document>"#;
        let (md, assets) = docx_markdown(xml, "", "doc", &Default::default(), |_, _| false);
        assert!(md.contains("# 第一章"), "{md}");
        assert!(md.contains("**粗体** 正文"), "{md}");
        assert!(md.contains("- 列表项"), "{md}");
        assert!(md.contains("| H1 | H2 |"), "{md}");
        assert!(md.contains("| a | b |"), "{md}");
        assert!(assets.is_empty());
    }

    #[test]
    fn docx_image_asset() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:drawing><a:blip r:embed="rId5"/></w:drawing></w:r></w:p></w:body></w:document>"#;
        let rels = r#"<Relationships><Relationship Id="rId5" Type="image" Target="media/image1.png"/></Relationships>"#;
        let (md, assets) = docx_markdown(
            xml,
            rels,
            "报告",
            &Default::default(),
            |target: &str, out: &mut Vec<Vec<u8>>| {
                if target == "word/media/image1.png" {
                    out.push(vec![1, 2, 3]);
                    true
                } else {
                    false
                }
            },
        );
        assert!(
            md.contains("![图片](报告.assets/image1.png)") || md.contains("报告.assets/image1.png"),
            "{md}"
        );
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].0, "image1.png");
    }

    #[test]
    fn pdf_paragraphs_and_heading() {
        let text = "第一章 概述\n\n这是第一段，\n接着写。\n\n第二章\n\n第二段。\n";
        let md = pdf_text_to_md(text);
        assert!(md.contains("## 第一章 概述"), "{md}");
        assert!(md.contains("这是第一段，接着写。"), "{md}");
        assert!(md.contains("## 第二章"), "{md}");
        assert!(md.contains("第二段。"), "{md}");
    }

    #[test]
    fn target_naming() {
        assert_eq!(
            target_path(Path::new(r"D:\doc\报告.docx")),
            PathBuf::from(r"D:\doc\报告.md")
        );
        assert_eq!(
            target_path(Path::new("/tmp/a.b.pdf")),
            PathBuf::from("/tmp/a.b.md")
        );
        assert_eq!(
            target_path(Path::new("/tmp/a.md")),
            PathBuf::from("/tmp/a.md")
        );
    }

    #[test]
    fn kind_by_extension() {
        assert_eq!(SourceKind::of_path(Path::new("a.DOCX")), SourceKind::Docx);
        assert_eq!(SourceKind::of_path(Path::new("a.htm")), SourceKind::Html);
        assert_eq!(SourceKind::of_path(Path::new("a.pdf")), SourceKind::Pdf);
        assert_eq!(
            SourceKind::of_path(Path::new("a.txt")),
            SourceKind::Markdown
        );
    }
}
