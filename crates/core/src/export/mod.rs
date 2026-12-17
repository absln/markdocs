//! 把文档模型导出成 HTML。
//!
//! 为什么放在核心而不是视图层：导出只依赖 `Document`，不依赖窗口、不依赖字形度量，
//! 所以能在 CI 里用字符串断言钉住——这也正是当初把模型和渲染拆开的回报。
//!
//! 这里刻意**自己走一遍模型**而不是转成 Markdown 再交给某个 md 库：
//! 模型里已经有解析好的行内样式（`runs`）、链接表、脚注表、表格网格，
//! 直接映射到 HTML 元素是纯翻译，不需要第二次解析，也不会因为重新解析而丢细节。

use crate::model::{Align, Block, BlockKind, Document, Style, Table};

/// 行内样式区间：`[start, end)` 上保持不变的那一段
struct Seg {
    start: usize,
    end: usize,
    style: Style,
    link: Option<usize>,
    /// 图片/脚注引用这类对象：整段直接输出这段 HTML，不取文字
    literal: Option<String>,
}

/// 生成完整 HTML 文件（带 `<head>` 和内联样式）。
pub fn to_html(doc: &Document, title: &str) -> String {
    let body = body_html(doc);
    format!(
        "<!DOCTYPE html>\n<html lang=\"zh-CN\">\n<head>\n<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{title}</title>\n<style>\n{style}</style>\n</head>\n<body>\n<main>\n{body}</main>\n</body>\n</html>\n",
        title = escape(title),
        style = CSS,
        body = body
    )
}

/// 只生成 `<main>` 里的内容，方便单测逐段断言。
pub fn body_html(doc: &Document) -> String {
    let mut out = String::new();
    // 列表要合并相邻块：连续的 `- ` 归一个 <ul>，连续的 `1.` 归一个 <ol>
    let mut list: Option<&'static str> = None;
    let close = |out: &mut String, list: &mut Option<&'static str>| {
        if let Some(tag) = list.take() {
            out.push_str("</");
            out.push_str(tag);
            out.push_str(">\n");
        }
    };
    for b in &doc.blocks {
        match &b.kind {
            BlockKind::Bullet | BlockKind::Task(_) => {
                if list != Some("ul") {
                    close(&mut out, &mut list);
                    out.push_str("<ul>\n");
                    list = Some("ul");
                }
                out.push_str("<li");
                if let BlockKind::Task(checked) = b.kind {
                    if checked {
                        out.push_str(" class=\"done\"");
                    }
                }
                out.push('>');
                if let BlockKind::Task(checked) = b.kind {
                    out.push_str(if checked {
                        "<input type=\"checkbox\" checked disabled> "
                    } else {
                        "<input type=\"checkbox\" disabled> "
                    });
                }
                out.push_str(&inline_html(b));
                out.push_str("</li>\n");
            }
            BlockKind::Ordered(_) => {
                if list != Some("ol") {
                    close(&mut out, &mut list);
                    out.push_str("<ol>\n");
                    list = Some("ol");
                }
                out.push_str("<li>");
                out.push_str(&inline_html(b));
                out.push_str("</li>\n");
            }
            other => {
                close(&mut out, &mut list);
                out.push_str(&block_html(b, other));
            }
        }
    }
    close(&mut out, &mut list);
    out
}

fn block_html(b: &Block, kind: &BlockKind) -> String {
    match kind {
        BlockKind::Paragraph => format!("<p>{}</p>\n", inline_html(b)),
        BlockKind::Heading(level) => {
            // Markdown 只有六级，模型里理论上不会超，但真超了也别生成 <h7>
            let level = (*level).clamp(1, 6);
            format!("<h{level}>{}</h{level}>\n", inline_html(b))
        }
        BlockKind::Quote => format!("<blockquote><p>{}</p></blockquote>\n", inline_html(b)),
        BlockKind::CodeFence(lang) => {
            let cls = match lang {
                Some(l) => format!(" class=\"language-{}\"", escape(l.as_str())),
                None => String::new(),
            };
            format!("<pre><code{cls}>{}</code></pre>\n", escape(&b.text))
        }
        BlockKind::ThematicBreak => "<hr>\n".to_string(),
        BlockKind::Image => {
            // `text` 是 URL，alt 留在原始行里，能抠出来就填上
            let alt = alt_of(b);
            format!(
                "<figure><img src=\"{}\" alt=\"{}\"></figure>\n",
                escape(&b.text),
                escape(&alt)
            )
        }
        BlockKind::Table => b
            .table
            .as_ref()
            .map(table_html)
            .unwrap_or_else(|| format!("<p>{}</p>\n", inline_html(b))),
        BlockKind::FootnoteDef => {
            let label = b
                .footnotes
                .first()
                .map(|(_, _, l)| l.clone())
                .unwrap_or_default();
            format!(
                "<div class=\"footnote\" id=\"fn-{}\"><sup>{}</sup> {}</div>\n",
                escape(&label),
                escape(&label),
                inline_html(b)
            )
        }
        // 行间公式：导出保留 `$$...$$` 原文，并放进 `.math` 里留给 MathJax/KaTeX
        // 这类前端脚本接手——生成图片会把公式变成位图，字号一改就糊，不值得
        BlockKind::Math => format!(
            "<div class=\"math\">\\[{} \\]</div>\n",
            escape(&b.text)
        ),
        // 定义行本身不该出现在成品里：它只是别处的引用目标
        BlockKind::LinkDef => String::new(),
        // 列表三种已经在上面合并处理
        BlockKind::Bullet | BlockKind::Task(_) | BlockKind::Ordered(_) => String::new(),
    }
}

fn table_html(t: &Table) -> String {
    let cols = t.cols();
    let mut out = String::from("<table>\n<thead><tr>");
    for c in 0..cols {
        let align = match t.aligns.get(c) {
            Some(Align::Center) => " style=\"text-align:center\"",
            Some(Align::Right) => " style=\"text-align:right\"",
            _ => "",
        };
        out.push_str(&format!("<th{align}>{}</th>", cell_html(t.cell(0, c))));
    }
    out.push_str("</tr></thead>\n<tbody>\n");
    for r in 0..t.rows.len() {
        out.push_str("<tr>");
        for c in 0..cols {
            let align = match t.aligns.get(c) {
                Some(Align::Center) => " style=\"text-align:center\"",
                Some(Align::Right) => " style=\"text-align:right\"",
                _ => "",
            };
            out.push_str(&format!("<td{align}>{}</td>", cell_html(t.cell(r + 1, c))));
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody>\n</table>\n");
    out
}

/// 表格单元格里的文字：模型只存了 TSV 原文，没有单元格级的样式表，
/// 所以这里就地跑一遍行内解析（`**粗**`、`` `码` ``、链接），再复用同一套渲染。
/// 代价是每个单元格解析一次——导出本来是一次性操作，这点开销换来的是不含原始标记的输出。
fn cell_html(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let inl = crate::inline::parse(text);
    let mut b = Block::new(0, BlockKind::Paragraph, inl.text);
    b.runs = inl.runs;
    b.links = inl.links;
    b.images = inl.images;
    b.footnotes = inl.footnotes;
    inline_html(&b)
}

/// 段落/标题/列表项/引用的行内部分：样式、链接、图片、脚注引用一起翻译。
fn inline_html(b: &Block) -> String {
    let segs = segments(b);
    let mut out = String::new();
    for seg in segs {
        if let Some(lit) = seg.literal {
            out.push_str(&lit);
            continue;
        }
        let text = b.text.get(seg.start..seg.end).unwrap_or("");
        if text.is_empty() {
            continue;
        }
        let mut piece = escape(text);
        // 从里到外：先文字，再样式，最后链接（链接是最外层语义）
        if seg.style.code {
            piece = format!("<code>{piece}</code>");
        }
        if seg.style.strike {
            piece = format!("<del>{piece}</del>");
        }
        if seg.style.italic {
            piece = format!("<em>{piece}</em>");
        }
        if seg.style.bold {
            piece = format!("<strong>{piece}</strong>");
        }
        if let Some(i) = seg.link {
            if let Some(l) = b.links.get(i) {
                piece = format!("<a href=\"{}\">{}</a>", escape(&l.href), piece);
            }
        }
        out.push_str(&piece);
    }
    out
}

/// 把一块文字切成「样式和链接都不变」的小段，同时把图片和脚注引用换成占位标签。
///
/// 一次扫描三类区间（`runs` 的样式、`links` 的链接、`images`/`footnotes` 的对象），
/// 每段内部样式与链接都是常量，所以只需要顺序拼接，不需要维护标签栈。
fn segments(b: &Block) -> Vec<Seg> {
    // 对象（图片、脚注引用）先单独抽出来：它们生成标签，不参与文字切段
    let obj_char_len = crate::model::OBJ_CHAR.len_utf8();
    let mut objects: Vec<(usize, usize, String)> = Vec::new();
    for img in &b.images {
        objects.push((
            img.pos,
            img.pos + obj_char_len,
            format!(
                "<img src=\"{}\" alt=\"\" class=\"inline\">",
                escape(&img.url)
            ),
        ));
    }
    for (start, end, label) in &b.footnotes {
        // 定义块里那条 `(0,0,label)` 备忘不是引用，跳过（否则会死循环/空标签）
        if end <= start {
            continue;
        }
        objects.push((
            *start,
            *end,
            format!(
                "<sup class=\"fn\"><a href=\"#fn-{}\">{}</a></sup>",
                escape(label),
                escape(label)
            ),
        ));
    }
    objects.sort_by_key(|(s, _, _)| *s);
    // 行内公式：导出 HTML 里不渲染成图（那要内置排版器），原样吐回 `$…$`，
    // 阅读端（Typora/Obsidian/网页的 MathJax）自己认得
    for (pos, src) in &b.inline_math {
        objects.push((*pos, *pos + obj_char_len, format!("${}$", escape(src))));
    }
    objects.sort_by_key(|(s, _, _)| *s);

    let mut segs = Vec::new();
    let mut pos = 0usize;
    let push_text = |from: usize, to: usize, segs: &mut Vec<Seg>| {
        if to <= from {
            return;
        }
        // 边界集合：文本区间端点 + 样式变化点 + 链接变化点
        let mut cuts = vec![from, to];
        let mut off = 0usize;
        for r in &b.runs {
            off += r.len;
            if off > from && off < to {
                cuts.push(off);
            }
        }
        for l in &b.links {
            if l.start > from && l.start < to {
                cuts.push(l.start);
            }
            if l.end > from && l.end < to {
                cuts.push(l.end);
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let (s, e) = (w[0], w[1]);
            if e <= s {
                continue;
            }
            segs.push(Seg {
                start: s,
                end: e,
                style: style_at(b, s),
                link: link_at(b, s),
                literal: None,
            });
        }
    };

    for (s, e, html) in objects {
        push_text(pos, s, &mut segs);
        segs.push(Seg {
            start: s,
            end: e,
            style: Style::PLAIN,
            link: None,
            literal: Some(html),
        });
        pos = e;
    }
    push_text(pos, b.text.len(), &mut segs);
    segs
}

fn style_at(b: &Block, pos: usize) -> Style {
    let mut off = 0usize;
    for r in &b.runs {
        if pos < off + r.len {
            return r.style;
        }
        off += r.len;
    }
    Style::PLAIN
}

fn link_at(b: &Block, pos: usize) -> Option<usize> {
    b.links
        .iter()
        .position(|l| pos >= l.start && pos < l.end)
}

/// 从 `![alt](url)` 的原始行里抠 alt；抠不到就空串（宁可少个描述，别猜）
fn alt_of(b: &Block) -> String {
    let src = b.source.as_deref().unwrap_or("");
    let Some(rest) = src.trim_start().strip_prefix("![") else {
        return String::new();
    };
    match rest.split_once("](") {
        Some((alt, _)) => alt.to_string(),
        None => String::new(),
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

const CSS: &str = r#"
:root { color-scheme: light dark; }
body {
  margin: 0; background: #faf9f7; color: #26262b;
  font: 17px/1.75 "Microsoft YaHei", "PingFang SC", "Noto Sans CJK SC", system-ui, sans-serif;
}
main { max-width: 760px; margin: 0 auto; padding: 48px 24px 96px; }
h1, h2, h3, h4, h5, h6 { line-height: 1.35; margin: 1.6em 0 0.6em; }
h1 { font-size: 2em; } h2 { font-size: 1.55em; } h3 { font-size: 1.28em; }
p, li, blockquote { margin: 0.85em 0; }
a { color: #1a73e8; }
code {
  font-family: Consolas, "Cascadia Mono", monospace; font-size: 0.92em;
  background: #f0eeea; border-radius: 4px; padding: 0.1em 0.3em;
}
pre { background: #f0eeea; border-radius: 8px; padding: 14px 16px; overflow-x: auto; }
pre code { background: none; padding: 0; font-size: 0.9em; line-height: 1.55; }
blockquote { border-left: 3px solid #d6d3cd; margin-left: 0; padding-left: 16px; color: #5b5b63; }
hr { border: none; border-top: 1px solid #e2dfda; margin: 2em 0; }
table { border-collapse: collapse; margin: 1.2em 0; width: 100%; font-size: 0.95em; }
th, td { border: 1px solid #dcd9d4; padding: 8px 10px; text-align: left; vertical-align: top; }
th { background: #f2f0ec; font-weight: 700; }
img { max-width: 100%; height: auto; }
figure { margin: 1.2em 0; }
ul, ol { padding-left: 1.6em; }
li.done { color: #9aa0a6; }
li input { margin-right: 6px; vertical-align: middle; }
.footnote { font-size: 0.9em; color: #5b5b63; border-top: 1px solid #e2dfda; padding-top: 8px; }
.footnote sup { color: #9aa0a6; margin-right: 4px; }
sup.fn a { text-decoration: none; }
@media (prefers-color-scheme: dark) {
  body { background: #1e1e24; color: #d9d9de; }
  code, pre { background: #2a2a33; }
  th { background: #26262e; }
  th, td { border-color: #3a3a45; }
  blockquote { border-color: #3a3a45; color: #a8a8b2; }
  hr { border-color: #3a3a45; }
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Block;

    fn doc(md: &str) -> Document {
        crate::editor::Editor::from_markdown(md).doc
    }

    #[test]
    fn headings_paragraphs_and_inline_styles() {
        let d = doc("# 标题\n\n普通 **粗** 与 `码`。\n");
        let html = body_html(&d);
        assert!(html.contains("<h1>标题</h1>"), "{html}");
        assert!(html.contains("<strong>粗</strong>"), "{html}");
        assert!(html.contains("<code>码</code>"), "{html}");
    }

    #[test]
    fn lists_merge_into_one_element_and_switch_kind() {
        let d = doc("- a\n- b\n\n1. x\n2. y\n");
        let html = body_html(&d);
        assert_eq!(html.matches("<ul>").count(), 1, "{html}");
        assert_eq!(html.matches("</ul>").count(), 1, "{html}");
        assert_eq!(html.matches("<ol>").count(), 1, "{html}");
        // 列表项不能漏，也不能把 `- ` 前缀写进正文
        assert_eq!(html.matches("<li>").count(), 4, "{html}");
        assert!(!html.contains("- a"), "{html}");
    }

    #[test]
    fn code_block_is_escaped_and_language_kept() {
        let d = doc("```rust\nlet x = a < b;\n```\n");
        let html = body_html(&d);
        assert!(html.contains("language-rust"), "{html}");
        assert!(html.contains("a &lt; b"), "{html}");
        assert!(!html.contains("```"), "{html}");
    }

    #[test]
    fn table_keeps_header_and_alignment() {
        let d = doc("| a | b |\n| :-- | --: |\n| 1 | 2 |\n");
        let html = body_html(&d);
        assert!(html.contains("<th>a</th>"), "{html}");
        assert!(html.contains("<td style=\"text-align:right\">2</td>"), "{html}");
        assert!(html.contains("<td>1</td>"), "{html}");
    }

    #[test]
    fn footnote_ref_links_to_definition() {
        let d = doc("正文[^1]。\n\n[^1]: 说明\n");
        let html = body_html(&d);
        assert!(html.contains("href=\"#fn-1\""), "{html}");
        assert!(html.contains("id=\"fn-1\""), "{html}");
        // 引用处不能再吐出 `[^1]` 这种原始写法
        assert!(!html.contains("[^1]"), "{html}");
    }

    #[test]
    fn html_in_text_is_escaped() {
        let d = doc("看这个 <script>alert(1)</script> 和 a & b\n");
        let html = body_html(&d);
        assert!(!html.contains("<script>"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(html.contains("a &amp; b"), "{html}");
    }

    #[test]
    fn links_and_images_become_tags() {
        let d = doc("[文字](https://example.com) 与 ![图](./a.png)\n\n![块图](./b.png)\n");
        let html = body_html(&d);
        assert!(html.contains("<a href=\"https://example.com\">文字</a>"), "{html}");
        assert!(html.contains("src=\"./a.png\""), "{html}");
        assert!(html.contains("alt=\"块图\""), "{html}");
        // 图片原来的 `![]()` 写法不该残留
        assert!(!html.contains("]("), "{html}");
    }

    #[test]
    fn full_document_has_head_and_title() {
        let d = doc("# hi\n");
        let html = to_html(&d, "我的 文档");
        assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
        assert!(html.contains("<title>我的 文档</title>"), "{html}");
        assert!(html.contains("<h1>hi</h1>"), "{html}");
    }

    #[test]
    fn task_items_carry_checkbox_state() {
        let d = doc("- [x] 做完\n- [ ] 没做\n");
        let html = body_html(&d);
        assert!(html.contains("checked disabled"), "{html}");
        assert_eq!(html.matches("type=\"checkbox\"").count(), 2, "{html}");
    }

    #[test]
    fn link_definitions_do_not_leak_into_output() {
        let d = doc("[a][ref]\n\n[ref]: https://example.com\n");
        let html = body_html(&d);
        assert!(html.contains("<a href=\"https://example.com\">a</a>"), "{html}");
        assert!(!html.contains("[ref]:"), "{html}");
    }

    #[test]
    fn table_cells_render_inline_markup() {
        // 模型里单元格只存 TSV 原文，导出时才跑一遍行内解析，
        // 否则表格里会留下一堆没解释的 `**` 和反引号
        let d = doc("| 键 | 说明 |\n| --- | --- |\n| `Ctrl+S` | **保存** |\n");
        let html = body_html(&d);
        assert!(html.contains("<td><code>Ctrl+S</code></td>"), "{html}");
        assert!(html.contains("<td><strong>保存</strong></td>"), "{html}");
        assert!(!html.contains("`Ctrl+S`"), "{html}");
    }

    #[test]
    fn unused_block_import_is_referenced() {
        // `Block` 在上面 block_html 用到，这条只是提醒别把 import 删了
        let b = Block::new(1, BlockKind::Paragraph, "x");
        assert!(block_html(&b, &b.kind).contains("<p>x</p>"));
    }
}