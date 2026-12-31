//! 把文档模型导出成 HTML。
//!
//! 为什么放在核心而不是视图层：导出只依赖 `Document`，不依赖窗口、不依赖字形度量，
//! 所以能在 CI 里用字符串断言钉住——这也正是当初把模型和渲染拆开的回报。
//!
//! 这里刻意**自己走一遍模型**而不是转成 Markdown 再交给某个 md 库：
//! 模型里已经有解析好的行内样式（`runs`）、链接表、脚注表、表格网格，
//! 直接映射到 HTML 元素是纯翻译，不需要第二次解析，也不会因为重新解析而丢细节。

pub mod book;
pub mod check;
pub(crate) mod docx;
pub(crate) mod epub;
pub mod epub_check;
pub(crate) mod print;
pub(crate) mod site;

pub use book::{Book, BookImage, Chapter, ExportBundle, Target};

use std::collections::HashMap;

use crate::model::{Align, Block, BlockKind, Document, Style, Table};
use book::{WikiLookup, WikiTable, wiki_spans};

/// 一段「样式与链接都不变」的行内内容：要么是文字区间，要么是一个对象占位。
///
/// 对象只存下标，不预先拼 HTML——同一份切分同时喂给 HTML 与 DOCX 两种出口。
pub(crate) enum SegmentKind {
    Text { start: usize, end: usize },
    Image(usize),
    Footnote(usize),
    InlineMath(usize),
}

pub(crate) struct Segment {
    pub style: Style,
    pub link: Option<usize>,
    pub kind: SegmentKind,
}

/// 相对 `.md` 链接（`[见](./02-旧桥.md)`）在导出产物里的落法。
#[derive(Clone, Copy)]
pub(crate) enum MdLink<'a> {
    /// 原样保留：单篇 HTML 常与源文件同目录，相对路径仍可用
    Keep,
    /// 产物里没有对应页，降级成纯文本，免得点了 404
    Drop,
    /// 换成该章节在产物里的 href；返回 `None` 表示不是本书章节，按 `Drop` 处理
    Remap(&'a dyn Fn(&str) -> Option<String>),
}

/// 渲染上下文：单篇 HTML 用 `plain()`；成书导出时注入图片重映射、wiki 解析与 XHTML 自闭合。
#[derive(Clone, Copy)]
pub(crate) struct RenderCtx<'a> {
    /// md 里的图片 URL → 输出里要写的 src；`None` 表示保持原 URL（单篇导出）
    pub images: Option<&'a HashMap<String, String>>,
    /// 缺失图片是否直接丢掉（EPUB/DOCX 包里不能引用不存在的资源）；false 时保留原 src 便于作者发现
    pub drop_missing_images: bool,
    /// wiki 解析：名称表 + 「章节下标 → 该格式里的 href」
    pub wiki: Option<(&'a WikiTable, &'a dyn Fn(usize) -> String)>,
    /// 严格 XHTML（空洞元素自闭合）
    pub xhtml: bool,
    /// mermaid 代码块是否交给前端脚本画图（EPUB 包内没有脚本，只能留源码）
    pub mermaid: bool,
    /// 相对 `.md` 链接怎么落
    pub md_links: MdLink<'a>,
}

impl RenderCtx<'static> {
    pub(crate) fn plain() -> Self {
        RenderCtx {
            images: None,
            drop_missing_images: false,
            wiki: None,
            xhtml: false,
            mermaid: false,
            md_links: MdLink::Keep,
        }
    }
}

/// 是否指向本地另一个 Markdown 文件（`#锚点`、`https://`、`mailto:` 都不算）
pub(crate) fn is_relative_md(href: &str) -> bool {
    let h = href.trim();
    if h.is_empty() || h.starts_with('#') || h.starts_with("//") || h.contains("://") {
        return false;
    }
    h.split(['#', '?'])
        .next()
        .unwrap_or(h)
        .to_ascii_lowercase()
        .ends_with(".md")
}

/// 相对链接的文件名部分（去目录、去锚点），用于和章节 path 比对
pub(crate) fn link_file_name(href: &str) -> String {
    let path = href.trim().split(['#', '?']).next().unwrap_or(href);
    path.rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase()
}

/// 单页 HTML 打开就有的渲染脚本：公式（KaTeX）与 mermaid 图。
/// 走 CDN 而不是内联，是因为两者加起来几 MB，塞进每份产物不划算；
/// 没网时公式与图退化成原文，正文照样能读。
pub(crate) const HEAD_SCRIPTS: &str = "\
<link rel=\"stylesheet\" href=\"https://cdn.bootcdn.net/ajax/libs/KaTeX/0.16.9/katex.min.css\">\n\
<script defer src=\"https://cdn.bootcdn.net/ajax/libs/KaTeX/0.16.9/katex.min.js\"></script>\n\
<script defer src=\"https://cdn.bootcdn.net/ajax/libs/KaTeX/0.16.9/contrib/auto-render.min.js\"></script>\n\
<script defer src=\"https://cdn.bootcdn.net/ajax/libs/mermaid/10.9.0/mermaid.min.js\"></script>\n\
<script>document.addEventListener(\"DOMContentLoaded\",function(){\
if(window.renderMathInElement)renderMathInElement(document.body,{delimiters:[\
{left:\"\\\\[\",right:\"\\\\]\",display:true},{left:\"\\\\(\",right:\"\\\\)\",display:false}]});\
if(window.mermaid)mermaid.initialize({startOnLoad:true});});</script>\n";

/// 生成完整 HTML 文件（带 `<head>` 和内联样式）。
pub fn to_html(doc: &Document, title: &str) -> String {
    let body = body_html_ctx(
        doc,
        &RenderCtx {
            mermaid: true,
            ..RenderCtx::plain()
        },
    );
    format!(
        "<!DOCTYPE html>\n<html lang=\"zh-CN\">\n<head>\n<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{title}</title>\n<style>\n{style}</style>\n{scripts}</head>\n<body>\n<main>\n{body}</main>\n</body>\n</html>\n",
        title = escape(title),
        style = CSS,
        scripts = HEAD_SCRIPTS,
        body = body
    )
}

/// 一本书 → 目标形态的完整导出产物（纯内存、不写盘、不改源 `.md`）。
///
/// 导出前检查的告警会放在 `ExportBundle.warnings` 最前面：同一份问题清单，
/// 格式自身再补充（如缺图被丢弃），不另建一套告警通道。
pub fn build_bundle(target: Target, book: &Book) -> ExportBundle {
    let mut out = match target {
        Target::Html => {
            let mut b = ExportBundle::default();
            b.push_text("index.html", print::print_html(book));
            b
        }
        Target::Docx => docx::build(book),
        Target::Epub => epub::build(book),
        Target::Site => site::build(book),
    };
    let mut warnings: Vec<String> = check::check_book(book)
        .into_iter()
        .map(|i| i.message())
        .collect();
    warnings.append(&mut out.warnings);
    out.warnings = warnings;
    out
}

/// 整本书 → 打印友好的自包含单页 HTML（图片内嵌 data URI）。
/// 供"打印 / 另存 PDF"入口使用：生成后交给浏览器打印，不内置 PDF 引擎。
pub fn print_html(book: &Book) -> String {
    print::print_html(book)
}

/// 只生成 `<main>` 里的内容，方便单测逐段断言。
pub fn body_html(doc: &Document) -> String {
    body_html_ctx(doc, &RenderCtx::plain())
}

/// 带渲染上下文的正文 HTML（站点/EPUB/打印共用）。
pub(crate) fn body_html_ctx(doc: &Document, ctx: &RenderCtx) -> String {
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
                    let slash = if ctx.xhtml { "/" } else { "" };
                    let input = if checked {
                        format!("<input type=\"checkbox\" checked disabled{slash}> ")
                    } else {
                        format!("<input type=\"checkbox\" disabled{slash}> ")
                    };
                    out.push_str(&input);
                }
                out.push_str(&inline_html(b, ctx));
                out.push_str("</li>\n");
            }
            BlockKind::Ordered(_) => {
                if list != Some("ol") {
                    close(&mut out, &mut list);
                    out.push_str("<ol>\n");
                    list = Some("ol");
                }
                out.push_str("<li>");
                out.push_str(&inline_html(b, ctx));
                out.push_str("</li>\n");
            }
            other => {
                close(&mut out, &mut list);
                out.push_str(&block_html(b, other, ctx));
            }
        }
    }
    close(&mut out, &mut list);
    out
}

fn block_html(b: &Block, kind: &BlockKind, ctx: &RenderCtx) -> String {
    match kind {
        BlockKind::Paragraph => format!("<p>{}</p>\n", inline_html(b, ctx)),
        BlockKind::Heading(level) => {
            // Markdown 只有六级，模型里理论上不会超，但真超了也别生成 <h7>
            let level = (*level).clamp(1, 6);
            format!("<h{level}>{}</h{level}>\n", inline_html(b, ctx))
        }
        BlockKind::Quote => format!("<blockquote><p>{}</p></blockquote>\n", inline_html(b, ctx)),
        // 提示块标题行：`<aside class="callout callout-note"><p class="callout-title">注意</p>`
        // 后面的正文引号块各自还是 `<blockquote>`，样式上会被 CSS 归到同一个提示块里
        BlockKind::Callout(k) => format!(
            "<aside class=\"callout callout-{}\"><p class=\"callout-title\">{}</p></aside>\n",
            k.as_str(),
            escape(&crate::inline::callout_title(b))
        ),
        BlockKind::CodeFence(lang) => {
            // 语言名以 fence 原文为准：`Lang` 只归了高亮档位，认不出的语言名字会丢
            let name = b
                .fence_info
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| lang.map(|l| l.as_str()).filter(|s| !s.is_empty()));
            // mermaid 块交给前端画图：源码放进 `<pre class="mermaid">`，脚本按类名接管
            if ctx.mermaid && name.is_some_and(|n| n.eq_ignore_ascii_case("mermaid")) {
                return format!("<pre class=\"mermaid\">{}</pre>\n", escape(&b.text));
            }
            let cls = match name {
                Some(l) => format!(" class=\"language-{}\"", escape(l)),
                None => String::new(),
            };
            format!("<pre><code{cls}>{}</code></pre>\n", escape(&b.text))
        }
        BlockKind::ThematicBreak => {
            if ctx.xhtml {
                "<hr/>\n".to_string()
            } else {
                "<hr>\n".to_string()
            }
        }
        BlockKind::Image => {
            // `text` 是 URL，alt 留在原始行里，能抠出来就填上
            let alt = alt_of(b);
            let url = b.text.trim();
            let slash = if ctx.xhtml { "/" } else { "" };
            match ctx.images {
                // 有图片映射表：命中的写包内相对路径；未命中且要求丢弃时降级为 alt 文字
                Some(map) => match map.get(url) {
                    Some(src) => format!(
                        "<figure><img src=\"{}\" alt=\"{}\"{slash}></figure>\n",
                        escape(src),
                        escape(&alt)
                    ),
                    None if ctx.drop_missing_images => {
                        let shown = if alt.trim().is_empty() {
                            url
                        } else {
                            alt.as_str()
                        };
                        format!("<p class=\"missing-image\">[图片：{}]</p>\n", escape(shown))
                    }
                    None => format!(
                        "<figure><img src=\"{}\" alt=\"{}\"{slash}></figure>\n",
                        escape(url),
                        escape(&alt)
                    ),
                },
                None => format!(
                    "<figure><img src=\"{}\" alt=\"{}\"{slash}></figure>\n",
                    escape(url),
                    escape(&alt)
                ),
            }
        }
        BlockKind::Table => b
            .table
            .as_ref()
            .map(|t| table_html(t, ctx))
            .unwrap_or_else(|| format!("<p>{}</p>\n", inline_html(b, ctx))),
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
                inline_html(b, ctx)
            )
        }
        // 行间公式：导出保留 `$$...$$` 原文，并放进 `.math` 里留给 MathJax/KaTeX
        // 这类前端脚本接手——生成图片会把公式变成位图，字号一改就糊，不值得
        BlockKind::Math => format!("<div class=\"math\">\\[{} \\]</div>\n", escape(&b.text)),
        // 定义行本身不该出现在成品里：它只是别处的引用目标
        BlockKind::LinkDef => String::new(),
        // 原文块（我们认不出的扩展语法）：原样转义后放进 `<pre class="raw">`，
        // 既不会丢内容，也不会被当成段落把标记吃掉
        BlockKind::Raw => format!("<pre class=\"raw\">{}</pre>\n", escape(&b.text)),
        // 列表三种已经在上面合并处理
        BlockKind::Bullet | BlockKind::Task(_) | BlockKind::Ordered(_) => String::new(),
    }
}

fn table_html(t: &Table, ctx: &RenderCtx) -> String {
    let cols = t.cols();
    let mut out = String::from("<table>\n<thead><tr>");
    for c in 0..cols {
        let align = match t.aligns.get(c) {
            Some(Align::Center) => " style=\"text-align:center\"",
            Some(Align::Right) => " style=\"text-align:right\"",
            _ => "",
        };
        out.push_str(&format!("<th{align}>{}</th>", cell_html(t.cell(0, c), ctx)));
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
            out.push_str(&format!(
                "<td{align}>{}</td>",
                cell_html(t.cell(r + 1, c), ctx)
            ));
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody>\n</table>\n");
    out
}

/// 表格单元格里的文字：模型只存了 TSV 原文，没有单元格级的样式表，
/// 所以这里就地跑一遍行内解析（`**粗**`、`` `码` ``、链接），再复用同一套渲染。
/// 代价是每个单元格解析一次——导出本来是一次性操作，这点开销换来的是不含原始标记的输出。
fn cell_html(text: &str, ctx: &RenderCtx) -> String {
    if text.is_empty() {
        return String::new();
    }
    let inl = crate::inline::parse(text);
    let mut b = Block::new(0, BlockKind::Paragraph, inl.text);
    b.runs = inl.runs;
    b.links = inl.links;
    b.images = inl.images;
    b.footnotes = inl.footnotes;
    inline_html(&b, ctx)
}

/// 段落/标题/列表项/引用的行内部分：样式、链接、图片、脚注引用一起翻译。
fn inline_html(b: &Block, ctx: &RenderCtx) -> String {
    let mut out = String::new();
    for seg in segments_of(b) {
        let style = seg.style;
        match &seg.kind {
            SegmentKind::Image(i) => {
                let Some(img) = b.images.get(*i) else {
                    continue;
                };
                let src = match ctx.images {
                    Some(map) => match map.get(&img.url) {
                        Some(s) => s.clone(),
                        // 包里不能引用不存在的资源：直接不画；告警由 check 统一给
                        None if ctx.drop_missing_images => continue,
                        None => img.url.clone(),
                    },
                    None => img.url.clone(),
                };
                let slash = if ctx.xhtml { "/" } else { "" };
                out.push_str(&format!(
                    "<img src=\"{}\" alt=\"\" class=\"inline\"{slash}>",
                    escape(&src)
                ));
            }
            SegmentKind::Footnote(i) => {
                let Some((start, end, label)) = b.footnotes.get(*i) else {
                    continue;
                };
                if end <= start {
                    continue;
                }
                out.push_str(&format!(
                    "<sup class=\"fn\"><a href=\"#fn-{}\">{}</a></sup>",
                    escape(label),
                    escape(label)
                ));
            }
            SegmentKind::InlineMath(i) => {
                let Some((_, src)) = b.inline_math.get(*i) else {
                    continue;
                };
                // 行内公式：导出 HTML 里不渲染成图（那要内置排版器），原样吐回 `$…$`
                out.push_str(&format!("${}$", escape(src)));
            }
            SegmentKind::Text { start, end } => {
                let text = b.text.get(*start..*end).unwrap_or("");
                if text.is_empty() {
                    continue;
                }
                let mut piece = text_html(text, style, seg.link, ctx);
                // 从里到外：先文字，再样式，最后链接（链接是最外层语义）
                if style.code {
                    piece = format!("<code>{piece}</code>");
                }
                if style.strike {
                    piece = format!("<del>{piece}</del>");
                }
                if style.italic {
                    piece = format!("<em>{piece}</em>");
                }
                if style.bold {
                    piece = format!("<strong>{piece}</strong>");
                }
                if let Some(i) = seg.link {
                    if let Some(l) = b.links.get(i) {
                        if matches!(l.kind, crate::model::LinkKind::Wiki) {
                            // 双链：唯一命中就生成章节链接；断链/歧义保留 `[[名字]]` 现形，
                            // 不静默吞掉（告警由 check 另出）
                            let resolved =
                                ctx.wiki
                                    .and_then(|(table, href_of)| match table.lookup(&l.href) {
                                        WikiLookup::Unique(idx) => Some(href_of(idx)),
                                        _ => None,
                                    });
                            piece = match resolved {
                                Some(href) => format!(
                                    "<a class=\"wiki\" href=\"{}\">{}</a>",
                                    escape(&href),
                                    piece
                                ),
                                None => format!("[[{piece}]]"),
                            };
                        } else if is_relative_md(&l.href) {
                            piece = match ctx.md_links {
                                MdLink::Keep => {
                                    format!("<a href=\"{}\">{}</a>", escape(&l.href), piece)
                                }
                                MdLink::Drop => piece,
                                MdLink::Remap(f) => match f(&l.href) {
                                    Some(href) => {
                                        format!("<a href=\"{}\">{}</a>", escape(&href), piece)
                                    }
                                    None => piece,
                                },
                            };
                        } else {
                            piece = format!("<a href=\"{}\">{}</a>", escape(&l.href), piece);
                        }
                    }
                }
                out.push_str(&piece);
            }
        }
    }
    out
}

/// 行内纯文字 → HTML：转义 +（在非代码、非链接文字里）把 `[[目标]]` 翻成章节链接。
/// 断链/歧义时保留原样 `[[目标]]` 现形，不静默吞掉（告警由 check 另出）。
fn text_html(raw: &str, style: Style, link: Option<usize>, ctx: &RenderCtx) -> String {
    if style.code || link.is_some() {
        return escape(raw);
    }
    let Some((table, href_of)) = ctx.wiki else {
        return escape(raw);
    };
    let spans = wiki_spans(raw);
    if spans.is_empty() {
        return escape(raw);
    }
    let mut out = String::new();
    let mut pos = 0usize;
    for sp in spans {
        out.push_str(&escape(&raw[pos..sp.start]));
        match table.lookup(&sp.target) {
            WikiLookup::Unique(idx) => {
                let href = href_of(idx);
                out.push_str(&format!(
                    "<a class=\"wiki\" href=\"{}\">{}</a>",
                    escape(&href),
                    escape(&sp.display)
                ));
            }
            WikiLookup::Ambiguous | WikiLookup::Missing => {
                out.push_str(&escape(&raw[sp.start..sp.end]));
            }
        }
        pos = sp.end;
    }
    out.push_str(&escape(&raw[pos..]));
    out
}

/// 把一块内容切成「样式与链接都不变」的小段：文字区间 + 图片/脚注引用/行内公式对象。
///
/// 一次扫描三类区间（`runs` 的样式、`links` 的链接、`images`/`footnotes`/`inline_math` 的对象），
/// 每段内部样式与链接都是常量，所以只需要顺序拼接，不需要维护标签栈。
/// 分段不绑定输出格式：HTML 与 DOCX 共用这一份切分。
pub(crate) fn segments_of(b: &Block) -> Vec<Segment> {
    // 对象（图片、脚注引用、行内公式）先单独抽出来：它们不参与文字切段
    let obj_char_len = crate::model::OBJ_CHAR.len_utf8();
    let mut objects: Vec<(usize, usize, SegmentKind)> = Vec::new();
    for (i, img) in b.images.iter().enumerate() {
        objects.push((img.pos, img.pos + obj_char_len, SegmentKind::Image(i)));
    }
    for (i, (start, end, _label)) in b.footnotes.iter().enumerate() {
        // 定义块里那条 `(0,0,label)` 备忘不是引用，跳过（否则会死循环/空标签）
        if end <= start {
            continue;
        }
        objects.push((*start, *end, SegmentKind::Footnote(i)));
    }
    for (i, (pos, _src)) in b.inline_math.iter().enumerate() {
        objects.push((*pos, *pos + obj_char_len, SegmentKind::InlineMath(i)));
    }
    objects.sort_by_key(|(s, _, _)| *s);

    let mut segs = Vec::new();
    let mut pos = 0usize;
    let push_text = |from: usize, to: usize, segs: &mut Vec<Segment>| {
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
            segs.push(Segment {
                style: style_at(b, s),
                link: link_at(b, s),
                kind: SegmentKind::Text { start: s, end: e },
            });
        }
    };

    for (s, e, kind) in objects {
        push_text(pos, s, &mut segs);
        segs.push(Segment {
            style: Style::PLAIN,
            link: None,
            kind,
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
    b.links.iter().position(|l| pos >= l.start && pos < l.end)
}

/// 从 `![alt](url)` 的原始行里抠 alt；抠不到就空串（宁可少个描述，别猜）
pub(crate) fn alt_of(b: &Block) -> String {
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

pub(crate) const CSS: &str = r#"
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
/* 提示块：标题行 + 紧随其后的引用，左右各一条同色竖条 */
.callout { border-left: 4px solid #4f9cf9; background: #f4f8ff; border-radius: 0 6px 6px 0;
  padding: 8px 14px 2px; margin: 1.2em 0 0; }
.callout .callout-title { font-weight: 700; margin: 0.2em 0 0.4em; color: #2b6cb0; }
.callout-note { border-color: #4f9cf9; }
.callout-tip { border-color: #2f9e6f; }
.callout-warning { border-color: #d9a441; }
.callout-caution { border-color: #d9534f; }
.callout-important { border-color: #8b5cf6; }
blockquote:has(+ .callout), .callout + blockquote { margin-top: 0; }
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
        assert!(
            html.contains("<td style=\"text-align:right\">2</td>"),
            "{html}"
        );
        assert!(html.contains("<td>1</td>"), "{html}");
    }

    #[test]
    fn relative_md_detection_ignores_anchors_and_urls() {
        assert!(is_relative_md("./a.md"));
        assert!(is_relative_md("docs/b.MD#sec"));
        assert!(!is_relative_md("#anchor"));
        assert!(!is_relative_md("https://example.com/a.md"));
        assert!(!is_relative_md("imgs/a.png"));
        assert_eq!(link_file_name("./docs/B.md#x"), "b.md");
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
        assert!(
            html.contains("<a href=\"https://example.com\">文字</a>"),
            "{html}"
        );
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
        assert!(
            html.contains("<a href=\"https://example.com\">a</a>"),
            "{html}"
        );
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
        assert!(block_html(&b, &b.kind, &RenderCtx::plain()).contains("<p>x</p>"));
    }

    #[test]
    fn html_export_hands_mermaid_and_math_to_frontend() {
        let d = doc("```mermaid\ngraph TD\nA-->B\n```\n\n$$x^2$$\n");
        let html = to_html(&d, "t");
        assert!(html.contains("<pre class=\"mermaid\">graph TD"), "{html}");
        assert!(html.contains("katex.min.js"), "{html}");
        assert!(html.contains("mermaid.min.js"), "{html}");
        // 没脚本的产物里 mermaid 还是普通代码块
        let plain = body_html(&d);
        assert!(plain.contains("language-mermaid"), "{plain}");
    }
}
