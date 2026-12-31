//! 行内语法：解析、序列化、以及「光标处语法显形」的幽灵标记。
//!
//! ArcMD 的做法是「输入 `**粗体**` 即刻原地成形，按一次 ⌫ 退回字面原文」。
//! 本模块对应它的两个时刻：
//! - [`parse`]：把一行 Markdown 变成 (纯文本, runs)，标记被吃掉；
//! - [`ghost_markers`]：光标落入该块时，在 run 边界现算出应该显示的标记字符，
//!   只参与排版和绘制，不改数据 —— 所以「按 ⌫ 退回源码」不需要额外一条撤销记录。

use crate::model::{
    Block, BlockKind, CalloutKind, InlineImage, InlineLink, Lang, LinkKind, Run, Style,
};

/// 解析结果：纯文本 + 样式区间 + 行内图片 + 行内链接。
#[derive(Default)]
pub struct Inline {
    pub text: String,
    pub runs: Vec<Run>,
    pub images: Vec<InlineImage>,
    pub links: Vec<InlineLink>,
    /// 脚注引用：(文本字节位置, 标签)
    pub footnotes: Vec<(usize, usize, String)>,
    /// 行内公式：(文本字节位置, LaTeX 源码)。位置上是 `U+FFFC`。
    pub maths: Vec<(usize, String)>,
    /// 表格网格（只有 `BlockKind::Table` 会填）
    pub table: Option<crate::model::Table>,
    /// 独占一行图片的 alt（只有 `BlockKind::Image` 会填，`text` 里是 URL）
    pub image_alt: String,
}

fn push_run(runs: &mut Vec<Run>, style: Style, len: usize) {
    if len == 0 {
        return;
    }
    match runs.last_mut() {
        Some(last) if last.style == style => last.len += len,
        _ => runs.push(Run { len, style }),
    }
}

/// 扫描 `![alt](url)` 或 `![alt](url "title")`，返回 (alt, URL, 消耗字节数)。
fn scan_image(s: &str) -> Option<(String, String, usize)> {
    debug_assert!(s.starts_with("!["));
    let close = s.find("](")?;
    let alt = s[2..close].to_string();
    let after = &s[close + 2..];
    let end = after.find(')')?;
    let mut url = after[..end].trim();
    // 去掉可选的 title
    if let Some(sp) = url.find(char::is_whitespace) {
        let (u, rest) = url.split_at(sp);
        if rest.trim().starts_with('"') || rest.trim().starts_with('\'') {
            url = u;
        }
    }
    if url.is_empty() {
        return None;
    }
    Some((alt, url.to_string(), close + 2 + end + 1))
}

/// 扫描 `[text](url)` 或 `[text](url "title")`，返回 (可见文字, URL, 消耗字节数)。
///
/// 不支持嵌套方括号（`[a [b] c](url)`）——CommonMark 允许，但那种写法在文档里极少，
/// 为它维护一个括号配平栈不值得；扫不到就当成普通方括号字符。
fn scan_link(s: &str) -> Option<(String, String, usize)> {
    debug_assert!(s.starts_with('['));
    let close = s.find("](")?;
    let after = &s[close + 2..];
    let end = after.find(')')?;
    let mut href = after[..end].trim();
    if let Some(sp) = href.find(char::is_whitespace) {
        let (u, rest) = href.split_at(sp);
        if rest.trim().starts_with('"') || rest.trim().starts_with('\'') {
            href = u;
        }
    }
    if href.is_empty() {
        return None;
    }
    Some((
        s[1..close].to_string(),
        href.to_string(),
        close + 2 + end + 1,
    ))
}

/// `[文字][标签]` 的扫描：返回 (可见文字, 标签, 吃掉的原文字节数)
fn scan_ref_link(s: &str) -> Option<(String, String, usize)> {
    debug_assert!(s.starts_with('['));
    let close = s.find("][")?;
    let after = &s[close + 2..];
    let end = after.find(']')?;
    let label = after[..end].trim();
    if label.is_empty() {
        return None;
    }
    let visible = &s[1..close];
    if visible.is_empty() {
        return None;
    }
    Some((visible.to_string(), label.to_string(), close + 2 + end + 1))
}

/// 裸链接：`https://…`，吃到空白或中文标点为止。
///
/// 只在「词首」才认（前一个字符不是字母数字），否则 `xhttps://a` 这种会被误吃。
/// 认 `https://`、`http://`、`www.`（补成 `https://`）、`mailto:` 三种；
/// 返回 (显示文字, 真正打开的地址, 消耗字节数) —— 前两者经常不一样。
fn scan_bare_url(s: &str) -> Option<(String, String, usize)> {
    let kind = if s.starts_with("https://") || s.starts_with("http://") {
        0u8
    } else if s.starts_with("www.") {
        1
    } else if s.starts_with("mailto:") {
        2
    } else {
        return None;
    };
    let mut len = 0usize;
    for ch in s.chars() {
        let stop = ch.is_whitespace()
            || matches!(
                ch,
                '，' | '。' | '、' | '；' | '）' | '】' | '」' | '》' | '”' | '\u{3000}'
            );
        if stop {
            break;
        }
        // 英文标点里的收尾括号不纳入地址（`(见 https://a.com)`）
        if matches!(ch, ')' | ']' | '>' | '"' | ',' | ';' | '!') && len > 0 {
            break;
        }
        len += ch.len_utf8();
    }
    // 太短的一律当文字：`www.a`、`mailto:x` 都不像地址
    if len < 7 {
        return None;
    }
    let text = &s[..len];
    let href = match kind {
        0 => {
            // `https://` 后面必须有东西
            if text.len() <= text.find("//").map(|p| p + 2).unwrap_or(0) {
                return None;
            }
            text.to_string()
        }
        1 => {
            // `www.` 后面得有点域名
            if text.len() <= 4 || !text[4..].contains('.') {
                return None;
            }
            format!("https://{text}")
        }
        _ => {
            let rest = &text[7..];
            if rest.is_empty() || !rest.contains('@') {
                return None;
            }
            text.to_string()
        }
    };
    Some((text.to_string(), href, len))
}

/// 解析一行行内 Markdown。
///
/// 支持 `**粗体**`、`*斜体*`、`` `代码` ``、`~~删除线~~`、`[文字](链接)`，
/// 以及在 `defs` 里能查到的 `[文字][标签]` 和裸地址 `https://…`。
/// 代码片段内不再解析其余标记（与 CommonMark 一致）。
pub fn parse(src: &str) -> Inline {
    parse_with_defs(src, &std::collections::HashMap::new())
}

pub fn parse_with_defs(src: &str, defs: &std::collections::HashMap<String, String>) -> Inline {
    let mut text = String::with_capacity(src.len());
    let mut runs: Vec<Run> = Vec::new();
    let mut images: Vec<InlineImage> = Vec::new();
    let mut links: Vec<InlineLink> = Vec::new();
    let mut footnotes: Vec<(usize, usize, String)> = Vec::new();
    let mut maths: Vec<(usize, String)> = Vec::new();
    let mut style = Style::PLAIN;

    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest = &src[i..];
        // 行内图片：整段吃掉，文本里换成一个对象替换字符
        if rest.starts_with("![") {
            if let Some((alt, url, consumed)) = scan_image(rest) {
                images.push(InlineImage {
                    pos: text.len(),
                    url,
                    alt,
                    size: None,
                });
                text.push(crate::model::OBJ_CHAR);
                push_run(&mut runs, style, crate::model::OBJ_CHAR.len_utf8());
                i += consumed;
                continue;
            }
        }
        // 行内链接：标记吃掉，只留可见文字 + 区间表
        if rest.starts_with('[') {
            // 双链 `[[文档名]]`：只写名字，路径由项目索引解析（见 index::resolve_wiki）
            if rest.starts_with("[[") && !style.code {
                if let Some(close) = rest[2..].find("]]") {
                    let name = &rest[2..2 + close];
                    // `[[目标|显示文字]]`：`|` 后面是给读者看的别名
                    let (target, display) = match name.split_once('|') {
                        Some((t, d)) => (t.trim(), d.trim()),
                        None => (name.trim(), name.trim()),
                    };
                    let ok = !target.is_empty()
                        && !display.is_empty()
                        && !name.contains('[')
                        && !name.contains('\n');
                    if ok {
                        let start = text.len();
                        text.push_str(display);
                        push_run(&mut runs, style, display.len());
                        links.push(InlineLink {
                            start,
                            end: text.len(),
                            href: target.to_string(),
                            kind: LinkKind::Wiki,
                        });
                        i += 2 + close + 2;
                        continue;
                    }
                }
            }
            // 脚注引用 `[^1]`：文本里落一个上标字符，标签记进旁表
            if let Some(close) = rest.find(']') {
                let raw = &rest[..close + 1];
                if raw.starts_with("[^") {
                    let label = &raw[2..raw.len() - 1];
                    if let Some(sup) = superscript(label) {
                        let start = text.len();
                        text.push_str(&sup);
                        push_run(&mut runs, style, sup.len());
                        footnotes.push((start, text.len(), label.to_string()));
                        i += raw.len();
                        continue;
                    }
                }
            }
            if let Some((label, href, consumed)) = scan_link(rest) {
                let start = text.len();
                text.push_str(&label);
                push_run(&mut runs, style, label.len());
                links.push(InlineLink {
                    start,
                    end: text.len(),
                    href,
                    kind: LinkKind::Inline,
                });
                i += consumed;
                continue;
            }
            // 引用式：`[文字][标签]`，标签必须能在文档定义里查到，否则当普通文字
            if let Some((visible, label, consumed)) = scan_ref_link(rest) {
                if let Some(href) = defs.get(&label.to_lowercase()) {
                    let start = text.len();
                    text.push_str(&visible);
                    push_run(&mut runs, style, visible.len());
                    links.push(InlineLink {
                        start,
                        end: text.len(),
                        href: href.clone(),
                        kind: LinkKind::Reference(label),
                    });
                    i += consumed;
                    continue;
                }
            }
        }
        // 裸地址：可见文字就是地址本身，所以不改文本，只挂一条区间
        if (rest.starts_with("https://")
            || rest.starts_with("http://")
            || rest.starts_with("www.")
            || rest.starts_with("mailto:"))
            && !style.code
            && {
                // 词首才认
                let prev = src[..i].chars().next_back();
                !matches!(prev, Some(c) if c.is_alphanumeric() || c == '/' || c == '.' || c == '-')
            }
        {
            if let Some((text_url, href, consumed)) = scan_bare_url(rest) {
                let start = text.len();
                text.push_str(&text_url);
                push_run(&mut runs, style, text_url.len());
                links.push(InlineLink {
                    start,
                    end: text.len(),
                    href,
                    kind: LinkKind::Bare,
                });
                i += consumed;
                continue;
            }
        }
        // 转义的反引号：`\`` 是字面字符，不当 code span 开头（与序列化的转义配套）
        if rest.starts_with("\\`") {
            text.push('`');
            push_run(&mut runs, style, 1);
            i += 2;
            continue;
        }
        // 代码片段整体吃掉，内部不解析
        if rest.starts_with('`') && !style.code {
            if let Some(end) = rest[1..].find('`') {
                let inner = &rest[1..1 + end];
                text.push_str(inner);
                push_run(&mut runs, style.with_code(), inner.len());
                i += 1 + end + 1;
                continue;
            }
        }
        // 行内公式 `$x^2$`：和行内图片一样换成对象替换字符，源码进旁表。
        // 放在代码片段之后——反引号里的 `$` 不该被当成公式
        if rest.starts_with('$') && !style.code {
            if let Some((src_math, consumed)) = scan_inline_math(rest) {
                maths.push((text.len(), src_math));
                text.push(crate::model::OBJ_CHAR);
                push_run(&mut runs, style, crate::model::OBJ_CHAR.len_utf8());
                i += consumed;
                continue;
            }
        }
        if rest.starts_with("**") {
            style.bold = !style.bold;
            i += 2;
            continue;
        }
        if rest.starts_with("~~") {
            style.strike = !style.strike;
            i += 2;
            continue;
        }
        if rest.starts_with('*') {
            style.italic = !style.italic;
            i += 1;
            continue;
        }
        let c = rest.chars().next().unwrap();
        let len = c.len_utf8();
        text.push(c);
        push_run(&mut runs, style, len);
        i += len;
    }

    Inline {
        text,
        runs,
        images,
        links,
        footnotes,
        maths,
        table: None,
        image_alt: String::new(),
    }
}

/// 扫一段行内公式：`rest` 以 `$` 开头，返回 (源码, 吃掉字节数)。
///
/// 故意的保守：`$$`（行间）、`$ ` 开头、`x$ ` 结尾、跨行、内容为空都当普通字符，
/// 宁可让用户多打一个空格重新写，也不要把一句带美元符号的正文整段吞进公式。
fn scan_inline_math(rest: &str) -> Option<(String, usize)> {
    let r = rest.strip_prefix('$')?;
    if r.starts_with('$') {
        return None;
    }
    let bytes = r.as_bytes();
    if bytes.is_empty() || bytes[0] == b' ' || bytes[0] == b'\t' {
        return None;
    }
    let mut j = 0usize;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b'\n' => return None,
            b'$' => {
                let src = &r[..j];
                if src.trim().is_empty() || src.ends_with(' ') || src.ends_with('\t') {
                    return None;
                }
                return Some((src.to_string(), 1 + j + 1));
            }
            _ => j += 1,
        }
    }
    None
}

/// 把模型的 runs 还原成 Markdown 行内串。
///
/// 逐字节走一遍文本，顺手在图片位置写回 `![](url)`、在链接区间边界写回
/// `[` / `](href)`——图片和链接都是"旁表里的一条记录"，序列化时才重新长成语法。
pub fn serialize_inline(block: &Block) -> String {
    if let Some(src) = &block.source {
        return src.clone();
    }
    let text = &block.text;
    let mut out = String::with_capacity(text.len() + 8);
    let mut acc = 0usize;
    for r in &block.runs {
        let end = (acc + r.len).min(text.len());
        if end <= acc {
            continue;
        }
        // code run 的内容里出现字面反引号：单反引号 span 表示不了它，硬写会把
        // 标记和字面字符叠在一起（行首凑够三个就是围栏头，重析整段被吞）。
        // 降级为正文写出（反引号转义），宁丢样式不丢字。
        // 脏数据的 acc/end 可能落在字符中间，用 get 探测、切不动就按原样写。
        let degraded = r.style.code && text.get(acc..end).is_some_and(|seg| seg.contains('`'));
        let mstyle = if degraded {
            Style {
                code: false,
                ..r.style
            }
        } else {
            r.style
        };
        out.push_str(&mstyle.open_markers());
        let mut p = acc;
        while p < end {
            for l in &block.links {
                if l.start == p {
                    match l.kind {
                        // 裸地址本来就在文本里，不加标记
                        LinkKind::Bare => {}
                        LinkKind::Wiki => {
                            out.push_str("[[");
                            // 有别名时把目标补在 `|` 前面：可见文字已经逐字输出了
                            let shown = text.get(l.start..l.end).unwrap_or("");
                            if shown != l.href {
                                out.push_str(&l.href);
                                out.push('|');
                            }
                        }
                        _ => out.push('['),
                    }
                }
            }
            // 旁表（链接 / 图片 / 脚注）的位置若被编辑操作挪到字符中间，按字节跳到下一个边界，
            // 宁可少写一个标记也不能让整次导出崩在这里。
            let Some(ch) = text.get(p..).and_then(|s| s.chars().next()) else {
                p += 1;
                continue;
            };
            // 脚注引用：上标字符换回 `[^标签]`，整段跳过。
            // 定义块里那条 `(0, 0, 标签)` 是标签备忘、不是引用（end == start），跳过它。
            if let Some((_, end, label)) = block
                .footnotes
                .iter()
                .find(|(pos, end, _)| *pos == p && *end > p)
            {
                out.push_str("[^");
                out.push_str(label);
                out.push(']');
                p = *end;
                continue;
            }
            if ch == crate::model::OBJ_CHAR {
                if let Some(img) = block.images.iter().find(|i| i.pos == p) {
                    out.push_str("![");
                    out.push_str(&img.alt);
                    out.push_str("](");
                    out.push_str(&img.url);
                    out.push(')');
                    p += ch.len_utf8();
                    continue;
                }
                // 行内公式：把占位符换回 `$源码$`
                if let Some((_, src)) = block.inline_math.iter().find(|(pos, _)| *pos == p) {
                    out.push('$');
                    out.push_str(src);
                    out.push('$');
                    p += ch.len_utf8();
                    continue;
                }
            }
            // 字面反引号转义：正文里的 ` 若原样写出，重解析会把它当成 code span 的
            // 开头（成对时）或围栏头的一部分（行首凑够三个时），整段语义漂移。
            // 普通字符一律转义；被降级的 code run 也按正文转义。
            if ch == '`' && (!r.style.code || degraded) {
                out.push_str("\\`");
            } else {
                out.push(ch);
            }
            p += ch.len_utf8();
            for l in &block.links {
                if l.end == p {
                    // 按原写法吐回去：`[t](u)` / `[t][a]`；裸地址本来就在文本里，不加标记
                    match &l.kind {
                        LinkKind::Inline => {
                            out.push_str("](");
                            out.push_str(&l.href);
                            out.push(')');
                        }
                        LinkKind::Reference(label) => {
                            out.push_str("][");
                            out.push_str(label);
                            out.push(']');
                        }
                        LinkKind::Bare => {}
                        LinkKind::Wiki => out.push_str("]]"),
                    }
                }
            }
        }
        out.push_str(&mstyle.close_markers());
        acc = end;
    }
    out
}

/// 解析独占一行的图片：成功返回 (alt, URL)。
pub fn parse_image_line(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("![")?;
    let close = rest.find("](")?;
    let alt = &rest[..close];
    let after = &rest[close + 2..];
    let end = after.rfind(')')?;
    if end + 1 != after.len() {
        return None;
    }
    let url = after[..end].trim();
    if url.is_empty() {
        return None;
    }
    Some((alt, url))
}

/// 块前缀（`# `、`- `、`> `、` ```rust `）。
pub fn block_prefix(kind: BlockKind) -> String {
    match kind {
        BlockKind::Paragraph => String::new(),
        BlockKind::Heading(level) => format!("{} ", "#".repeat(level.clamp(1, 6) as usize)),
        BlockKind::Bullet => "- ".to_string(),
        BlockKind::Task(true) => "- [x] ".to_string(),
        BlockKind::Task(false) => "- [ ] ".to_string(),
        BlockKind::Ordered(n) => format!("{n}. "),
        BlockKind::Quote => "> ".to_string(),
        // 提示块：这一行只有标记本身，正文在后面的引用块里
        BlockKind::Callout(k) => format!("> [!{}]", k.as_str()),
        BlockKind::CodeFence(lang) => match lang {
            Some(l) => format!("```{}", l.as_str()),
            None => "```".to_string(),
        },
        BlockKind::ThematicBreak => "---".to_string(),
        BlockKind::Image => "![](".to_string(),
        // 只由 `serialize_table` 负责，没有单行前缀
        BlockKind::Table => String::new(),
        // 公式块由 `$$` 包起来，前缀由 `serialize_block` 单独处理
        BlockKind::Math => String::new(),
        // 定义行的原文本身就是整行
        BlockKind::LinkDef => String::new(),
        BlockKind::FootnoteDef => String::new(),
        // 原文块：整行就是原文，不加任何前缀
        BlockKind::Raw => String::new(),
    }
}

/// 从网格重新生成表（只有块被编辑过、`source` 已丢时才走到这里）。
pub fn serialize_table(t: &crate::model::Table) -> String {
    let cols = t.cols();
    let mut out = String::new();
    let row = |cells: &[String]| -> String {
        let mut s = String::from("|");
        for i in 0..cols {
            let c = cells.get(i).map(|x| x.as_str()).unwrap_or("");
            s.push(' ');
            s.push_str(c);
            s.push_str(" |");
        }
        s.push('\n');
        s
    };
    out.push_str(&row(&t.header));
    let mut sep = String::from("|");
    for i in 0..cols {
        sep.push_str(match t.align_of(i) {
            crate::model::Align::Left => " --- |",
            crate::model::Align::Center => " :--: |",
            crate::model::Align::Right => " ---: |",
        });
    }
    sep.push('\n');
    out.push_str(&sep);
    for r in &t.rows {
        out.push_str(&row(r));
    }
    out.pop();
    out
}

/// 整块序列化（含前缀）。
pub fn serialize_block(block: &Block) -> String {
    if let Some(src) = &block.source {
        return src.clone();
    }
    if block.kind == BlockKind::Math {
        // 编辑过的公式块：重新包上 `$$`
        let body = block.text.trim_end_matches('\n');
        return if body.is_empty() {
            "$$\n$$".to_string()
        } else {
            format!("$$\n{body}\n$$")
        };
    }
    if let BlockKind::CodeFence(_) = block.kind {
        // 编辑过的代码块：按模型重新长成围栏块。语言优先用 `fence_info`
        // （`json`/`sql` 这些 `Lang` 认不出的名字只有它记得住），
        // 收尾围栏也在这里补上——漏了它，存一次盘代码块就「打开」了
        let info = block
            .fence_info
            .clone()
            .or_else(|| match block.kind {
                BlockKind::CodeFence(Some(l)) => Some(l.as_str().to_string()),
                _ => None,
            })
            .filter(|s| !s.trim().is_empty());
        let open = match info {
            Some(n) => format!("```{}", n.trim()),
            None => "```".to_string(),
        };
        let body = block.text.trim_end_matches('\n');
        return if body.is_empty() {
            format!("{open}\n```")
        } else {
            format!("{open}\n{body}\n```")
        };
    }
    if block.kind == BlockKind::FootnoteDef {
        // 改过正文的脚注定义：用块里记着的标签重新长成 `[^1]: 正文`
        let label = block
            .footnotes
            .first()
            .map(|(_, _, l)| l.clone())
            .unwrap_or_else(|| "1".to_string());
        return format!("[^{}]: {}", label, serialize_inline(block));
    }
    if block.kind == BlockKind::Table {
        let aligns = block
            .table
            .as_ref()
            .map(|t| t.aligns.clone())
            .unwrap_or_default();
        return serialize_table(&crate::model::Table::from_tsv(&block.text, aligns));
    }
    if block.kind == BlockKind::ThematicBreak {
        return "---".to_string();
    }
    if block.kind == BlockKind::Image {
        // 没编辑过的图片块走上面的 source 原样写回；走到这里按模型重新生成，
        // alt 跟着块一起存，编辑 URL 不会把读者看的说明吃掉
        return format!("![{}]({})", block.image_alt, block.text);
    }
    // 提示块标记行：`> [!note]`（有自定义标题就接在后面）
    if let BlockKind::Callout(k) = block.kind {
        let depth = "> ".repeat(block.indent as usize + 1);
        let marker = format!("{depth}[!{}]", k.as_str());
        let body = serialize_inline(block);
        return if body.trim().is_empty() {
            marker
        } else {
            format!("{marker} {}", body.trim())
        };
    }
    let mut s = block_prefix(block.kind);
    // 引用用 `indent` 记「额外层数」：`> > x` 的 indent 是 1，写回就得多一个 `> `
    if block.kind == BlockKind::Quote && block.indent > 0 {
        s = "> ".repeat(block.indent as usize + 1);
    }
    s.push_str(&serialize_inline(block));
    // 缩进是排版属性，写回时要还原成行首空格（每级 2 个），否则存一次盘
    // 嵌套结构就被拍平了。代码块/标题/分隔线不会有缩进，这里统一挡掉。
    if block.indent > 0 {
        match block.kind {
            BlockKind::Bullet
            | BlockKind::Ordered(_)
            | BlockKind::Task(_)
            | BlockKind::Paragraph => {
                s = format!("{}{s}", "  ".repeat(block.indent as usize));
            }
            _ => {}
        }
    }
    s
}

/// 列表项与引用行：相邻时按「紧凑写法」拼接，中间不补空行。
/// 原文块（`Raw`）也一样——它本来就是逐行吞进来的，补空行等于往文件里插内容。
fn is_list_like(b: &Block) -> bool {
    matches!(
        b.kind,
        BlockKind::Bullet
            | BlockKind::Task(_)
            | BlockKind::Ordered(_)
            | BlockKind::Quote
            | BlockKind::Callout(_)
            | BlockKind::Raw
    )
}

/// 缩进块的首行看起来像列表/引用（`- x`、`1. x`、`> x`）时不当代码块：
/// 那更可能是上一级列表里的嵌套项。
fn looks_like_nested_list(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") || t.starts_with("> ") {
        return true;
    }
    let mut chars = t.chars();
    let mut digits = 0;
    while let Some(c) = chars.clone().next() {
        if c.is_ascii_digit() {
            chars.next();
            digits += 1;
        } else {
            break;
        }
    }
    digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "))
}

/// 原文块的收尾方式
#[derive(Clone, Copy)]
enum RawClose {
    /// `:::note` 这类容器围栏，到单独一行 `:::` 收尾
    Fence,
    /// HTML 注释块，到含 `-->` 的一行收尾
    Comment,
    /// MkDocs `!!! note` 提示块：吞掉紧随其后的空行 / 四空格缩进正文
    Admonition,
}

/// 是不是容器围栏的开头（`:::note` / `:::`）
fn is_container_fence(line: &str) -> bool {
    line.trim_start().starts_with(":::")
}

/// 是不是容器围栏的收尾行（整行只有冒号，且至少三个）
fn closes_container_fence(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 3 && t.chars().all(|c| c == ':')
}

/// 造一个原文块：`text` 与 `source` 都是原始行，写回时逐字输出
fn raw_block(line: &str) -> (BlockKind, Inline, String) {
    let len = line.len();
    (
        BlockKind::Raw,
        Inline {
            text: line.to_string(),
            runs: if len == 0 {
                vec![]
            } else {
                vec![Run {
                    len,
                    style: Style::PLAIN,
                }]
            },
            images: vec![],
            links: Vec::new(),
            footnotes: Vec::new(),
            maths: Vec::new(),
            table: None,
            image_alt: String::new(),
        },
        line.to_string(),
    )
}

/// 连续的四空格行合成一个缩进代码块：返回（每行剥掉 4 空格后的正文, 原始行）
fn consume_indented_code<'a, I: Iterator<Item = &'a str>>(
    first: &'a str,
    lines: &mut std::iter::Peekable<I>,
) -> (String, String) {
    let mut text = String::new();
    let mut raw = String::new();
    let mut cur = Some(first);
    while let Some(l) = cur {
        // 缩进里多出来的空格保留（Markdown 里 8 空格 = 代码里 4 空格）
        text.push_str(l.get(4..).unwrap_or(""));
        text.push('\n');
        raw.push_str(l);
        raw.push('\n');
        cur = match lines.peek() {
            Some(next) if next.starts_with("    ") && !next.trim().is_empty() => {
                Some(lines.next().unwrap())
            }
            _ => None,
        };
    }
    // 原始行末尾不留换行：块间分隔由 serialize_document 负责
    while raw.ends_with('\n') {
        raw.pop();
    }
    (text, raw)
}

/// 文档序列化：块之间用空行分隔（与 Typora/ArcMD 一致）。
///
/// 空块本身就是「一个空行」，所以它两侧不再额外补空行——否则读进来再写出去，
/// 文件里的每个空行都会翻倍。
pub fn serialize_document(doc: &crate::model::Document) -> String {
    serialize_blocks(&doc.blocks)
}

/// 和 `serialize_document` 同一套拼接规则，只是把「每个块在结果里的起始字节」也带出来。
///
/// 源码模式切换时靠它把「块 + 块内字节」换算成整篇文本里的偏移，反过来也一样；
/// 规则只写一遍，就不会出现「偏移和真实文本差一个换行」的错位。
pub fn serialize_blocks_with_spans(blocks: &[Block]) -> (String, Vec<usize>) {
    let mut out = String::new();
    let mut spans = Vec::with_capacity(blocks.len());
    let blank = |b: &Block| {
        // 定义行不占视觉空间，写回时也不该在它两侧补空行——否则每读一次写一次
        // 就会往文件里插一堆空行
        matches!(b.kind, BlockKind::LinkDef | BlockKind::FootnoteDef)
            || (b.text.is_empty() && !matches!(b.kind, BlockKind::CodeFence(_) | BlockKind::Math))
    };
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            out.push('\n');
            let prev = &blocks[i - 1];
            let prev_fence = matches!(prev.kind, BlockKind::CodeFence(_));
            // 紧凑列表 / 连续引用行之间不能补空行：`- a` `- b` 之间补一个空行，
            // 写回去就从紧凑列表变成松散列表，每存一次文件都在变大
            let tight = is_list_like(prev) && is_list_like(b);
            if !blank(prev) && !blank(b) && !prev_fence && !tight {
                out.push('\n');
            }
        }
        spans.push(out.len());
        out.push_str(&serialize_block(b));
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    (out, spans)
}

/// 只要拼好的文本（不带每块起始偏移）
pub fn serialize_blocks(blocks: &[Block]) -> String {
    serialize_blocks_with_spans(blocks).0
}

/// 幽灵标记：`(字节位置, 标记文本)`。光标在本块时调用。
///
/// 只给出「应该在哪个位置显示什么字符」，不改 `block.text`，
/// 所以排版/命中测试只需在插入这些字符后的坐标系里算一次。
pub fn ghost_markers(block: &Block) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    if matches!(
        block.kind,
        BlockKind::CodeFence(_)
            | BlockKind::Image
            | BlockKind::Table
            | BlockKind::LinkDef
            | BlockKind::Math
            // 提示块：标记行不显示 `> [!note]`，标题由视图层单独画
            | BlockKind::Callout(_)
    ) {
        return out;
    }
    let mut acc = 0usize;
    for r in &block.runs {
        let open = r.style.open_markers();
        let close = r.style.close_markers();
        if !open.is_empty() {
            out.push((acc, open));
            out.push((acc + r.len, close));
        }
        acc += r.len;
    }
    let prefix = block_prefix(block.kind);
    if !prefix.is_empty() {
        out.push((0, prefix));
    }
    // 链接：Typora 的规矩是光标进块就把方括号现出来。
    // 只现 `[` `]`，不现 `](url)`——链接地址在模型里是旁表字段、不是文本，
    // 现出来也编辑不了，反而把一行撑爆（40 个字符的 URL 会顶穿版心）。
    // 目标地址改由状态栏显示。
    for l in &block.links {
        out.push((l.start, "[".to_string()));
        out.push((l.end, "]".to_string()));
    }
    out.sort_by_key(|(p, _)| *p);
    out
}

/// 从 Markdown 源码（整篇）分块解析。
pub fn parse_document(src: &str) -> Vec<(BlockKind, Inline, String)> {
    let mut out = Vec::new();
    let mut in_fence: Option<Option<Lang>> = None;
    let mut fence_buf = String::new();
    let mut fence_raw = String::new();
    // 原文块（`BlockKind::Raw`）的收尾方式：容器围栏 `:::` / HTML 注释 `-->`
    let mut raw_until: Option<RawClose> = None;
    // 定义表要先扫一遍：正文里的 `[文字][a]` 得能查到目标才能变成链接
    let defs = collect_defs(src);

    // 用 peekable 而不是 `for`：表格判定要看下一行是不是分隔行（`| --- | --- |`）
    let mut lines = src.lines().map(|l| l.trim_end_matches('\r')).peekable();
    while let Some(line) = lines.next() {
        if let Some(lang) = in_fence {
            if line.trim_start().starts_with("```") {
                let inline = Inline {
                    text: fence_buf.clone(),
                    runs: if fence_buf.is_empty() {
                        vec![]
                    } else {
                        vec![Run {
                            len: fence_buf.len(),
                            style: Style::PLAIN,
                        }]
                    },
                    images: vec![],
                    links: vec![],
                    footnotes: Vec::new(),
                    maths: Vec::new(),
                    table: None,
                    image_alt: String::new(),
                };
                // 写回时要带上收尾围栏，否则存一次文件就把代码块「打开」了
                let mut raw = fence_raw.clone();
                raw.push_str("```");
                out.push((BlockKind::CodeFence(lang), inline, raw));
                fence_buf.clear();
                fence_raw.clear();
                in_fence = None;
            } else {
                fence_buf.push_str(line);
                fence_buf.push('\n');
                fence_raw.push_str(line);
                fence_raw.push('\n');
            }
            continue;
        }

        if line.trim_start().starts_with("```") {
            let tag = line.trim_start().trim_start_matches('`').trim();
            in_fence = Some(if tag.is_empty() {
                None
            } else {
                Some(Lang::parse(tag))
            });
            fence_raw = line.to_string();
            fence_raw.push('\n');
            continue;
        }

        // ── 认不出的块级语法：原样保留（`BlockKind::Raw`）───────────────────
        // 只挑**确定是扩展语法**的三种写法，不动普通段落：
        //   `:::note` 自定义容器（到单独一行 `:::` 收尾）
        //   `<!-- ... -->` HTML 注释块（到 `-->` 收尾）
        //   `!!! note` MkDocs 提示块的标题行（正文仍是 Markdown，继续正常解析）
        // 这些行按「一行一块、text 就是原文」存，写回时逐行原样输出：
        // 用户写的东西一个字节都不会被我们改写。
        if let Some(close) = raw_until {
            match close {
                // 提示块：标题行之后的空行 / 四空格缩进正文都算它的
                RawClose::Admonition => {
                    if line.trim().is_empty() || line.starts_with("    ") || line.starts_with('\t')
                    {
                        out.push(raw_block(line));
                        continue;
                    }
                    raw_until = None; // 缩进结束，本行回到正常语法
                }
                RawClose::Fence => {
                    out.push(raw_block(line));
                    if closes_container_fence(line) {
                        raw_until = None;
                    }
                    continue;
                }
                RawClose::Comment => {
                    out.push(raw_block(line));
                    if line.contains("-->") {
                        raw_until = None;
                    }
                    continue;
                }
            }
        }
        if is_container_fence(line) {
            // 单行写法 `:::note 内容 :::` 自己就闭合了，别把后面整篇吞掉
            if line.matches(":::").count() < 2 {
                raw_until = Some(RawClose::Fence);
            }
            out.push(raw_block(line));
            continue;
        }
        if line.trim_start().starts_with("<!--") {
            if !line.contains("-->") {
                raw_until = Some(RawClose::Comment);
            }
            out.push(raw_block(line));
            continue;
        }
        if line.trim_start().starts_with("!!!") {
            raw_until = Some(RawClose::Admonition);
            out.push(raw_block(line));
            continue;
        }

        if line.trim().is_empty() {
            out.push((
                BlockKind::Paragraph,
                Inline {
                    text: String::new(),
                    runs: vec![],
                    images: vec![],
                    links: Vec::new(),
                    footnotes: Vec::new(),
                    maths: Vec::new(),
                    table: None,
                    image_alt: String::new(),
                },
                String::new(),
            ));
            continue;
        }

        // 行间公式 `$$...$$`：单行 `$$x$$` 与多行块都认。
        // 源码原样留在 `source` 里，写回时才不会把用户的换行改掉
        if let Some(rest) = line.trim_start().strip_prefix("$$") {
            let mut latex = String::new();
            let mut raw = String::new();
            let single = rest.strip_suffix("$$");
            match single {
                Some(inner) => {
                    latex.push_str(inner.trim());
                    raw.push_str(line);
                }
                None => {
                    // 第一行的剩余部分也算公式（`$$x + y` 这种写法）
                    let head = rest.trim_end();
                    if !head.is_empty() {
                        latex.push_str(head);
                        latex.push('\n');
                    }
                    raw.push_str(line);
                    raw.push('\n');
                    let mut closed = false;
                    for l in lines.by_ref() {
                        let t = l.trim();
                        if let Some(body) = t.strip_suffix("$$") {
                            if !body.trim().is_empty() {
                                latex.push_str(body.trim());
                                latex.push('\n');
                            }
                            raw.push_str(l);
                            closed = true;
                            break;
                        }
                        latex.push_str(l);
                        latex.push('\n');
                        raw.push_str(l);
                        raw.push('\n');
                    }
                    if !closed {
                        // 没有收尾 `$$` 就一路读到文末：当成公式块，别把后面的内容吃了
                    }
                }
            }
            while latex.ends_with('\n') {
                latex.pop();
            }
            while raw.ends_with('\n') {
                raw.pop();
            }
            let len = latex.len();
            out.push((
                BlockKind::Math,
                Inline {
                    text: latex,
                    runs: if len == 0 {
                        vec![]
                    } else {
                        vec![Run {
                            len,
                            style: Style::PLAIN,
                        }]
                    },
                    images: vec![],
                    links: vec![],
                    footnotes: Vec::new(),
                    maths: Vec::new(),
                    table: None,
                    image_alt: String::new(),
                },
                raw,
            ));
            continue;
        }

        // 四空格缩进代码块：只在「前面是空行/文档开头」时算，否则会吃掉列表的嵌套续行
        let after_blank = out
            .last()
            .map(|(_, inl, _)| inl.text.is_empty())
            .unwrap_or(true);
        if after_blank && line.starts_with("    ") && !looks_like_nested_list(line) {
            let (text, raw) = consume_indented_code(line, &mut lines);
            let len = text.len();
            out.push((
                BlockKind::CodeFence(None),
                Inline {
                    text,
                    runs: if len == 0 {
                        vec![]
                    } else {
                        vec![Run {
                            len,
                            style: Style::PLAIN,
                        }]
                    },
                    images: vec![],
                    links: vec![],
                    footnotes: Vec::new(),
                    maths: Vec::new(),
                    table: None,
                    image_alt: String::new(),
                },
                raw,
            ));
            continue;
        }

        if line.trim() == "---" || line.trim() == "***" {
            out.push((
                BlockKind::ThematicBreak,
                Inline {
                    text: String::new(),
                    runs: vec![],
                    images: vec![],
                    links: Vec::new(),
                    footnotes: Vec::new(),
                    maths: Vec::new(),
                    table: None,
                    image_alt: String::new(),
                },
                line.to_string(),
            ));
            continue;
        }

        // 独占一行的图片：![alt](url)
        if let Some((alt, url)) = parse_image_line(line.trim()) {
            out.push((
                BlockKind::Image,
                Inline {
                    text: url.to_string(),
                    runs: vec![],
                    images: vec![],
                    links: Vec::new(),
                    footnotes: Vec::new(),
                    maths: Vec::new(),
                    table: None,
                    image_alt: alt.to_string(),
                },
                line.to_string(),
            ));
            continue;
        }

        // 表格：当前行含 `|`，且下一行是 `| --- |` 这种分隔行
        if looks_like_table(line, lines.peek().copied()) {
            let (table, raw) = consume_table(line, &mut lines);
            // 文本用 TSV 存：光标、选区、撤销直接复用正文那一套坐标系
            let tsv = table.to_tsv();
            let len = tsv.len();
            out.push((
                BlockKind::Table,
                Inline {
                    text: tsv,
                    runs: if len == 0 {
                        vec![]
                    } else {
                        vec![Run {
                            len,
                            style: Style::PLAIN,
                        }]
                    },
                    images: vec![],
                    links: Vec::new(),
                    footnotes: Vec::new(),
                    maths: Vec::new(),
                    table: Some(table),
                    image_alt: String::new(),
                },
                raw,
            ));
            continue;
        }

        let (kind, rest) = split_prefix(line);
        // 定义行仍然是一个块（写回时原样吐），但排版高度为 0、不绘制
        if let Some((label, body)) = footnote_def(line) {
            let len = body.len();
            out.push((
                BlockKind::FootnoteDef,
                Inline {
                    text: body,
                    // runs 铺满正文：序列化要按 runs 走，界面上的样式段也靠它
                    runs: if len == 0 {
                        vec![]
                    } else {
                        vec![Run {
                            len,
                            style: Style::PLAIN,
                        }]
                    },
                    images: vec![],
                    links: Vec::new(),
                    // 标签存进 footnotes[0]，序列化和界面上的灰色上标都用它
                    footnotes: vec![(0, 0, label)],
                    maths: Vec::new(),
                    table: None,
                    image_alt: String::new(),
                },
                line.to_string(),
            ));
            continue;
        }
        if link_def(line).is_some() {
            out.push((
                BlockKind::LinkDef,
                Inline {
                    text: line.to_string(),
                    runs: vec![],
                    images: vec![],
                    links: Vec::new(),
                    footnotes: Vec::new(),
                    maths: Vec::new(),
                    table: None,
                    image_alt: String::new(),
                },
                line.to_string(),
            ));
            continue;
        }
        let inline = parse_with_defs(rest, &defs);
        out.push((kind, inline, line.to_string()));
    }

    // 未闭合的代码块也要落地，不能丢内容
    if let Some(lang) = in_fence {
        out.push((
            BlockKind::CodeFence(lang),
            Inline {
                text: fence_buf.clone(),
                runs: if fence_buf.is_empty() {
                    vec![]
                } else {
                    vec![Run {
                        len: fence_buf.len(),
                        style: Style::PLAIN,
                    }]
                },
                images: vec![],
                links: vec![],
                footnotes: Vec::new(),
                maths: Vec::new(),
                table: None,
                image_alt: String::new(),
            },
            fence_raw,
        ));
    }

    out
}

/// `[标签]: url` 的定义行 → (标签, 地址)
fn link_def(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let rest = t.strip_prefix('[')?;
    let close = rest.find(']')?;
    let label = rest[..close].trim();
    let after = rest[close + 1..].trim_start();
    let url = after.strip_prefix(':')?.trim();
    if label.is_empty() || url.is_empty() {
        return None;
    }
    // 地址里的空白之后通常是 `"标题"`，标题先不解析
    let url = url.split_whitespace().next().unwrap_or(url);
    Some((label.to_string(), url.to_string()))
}

/// 上标数字：脚注引用在正文里显示成 `¹²`，不用改排版——Unicode 上标字形本身就是小字抬高。
fn superscript(label: &str) -> Option<String> {
    const DIGITS: [char; 10] = [
        '\u{2070}', '\u{00b9}', '\u{00b2}', '\u{00b3}', '\u{2074}', '\u{2075}', '\u{2076}',
        '\u{2077}', '\u{2078}', '\u{2079}',
    ];
    if label.is_empty() || !label.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    // 前导 0 没意义（`[^01]` 按 1 算）
    let trimmed = label.trim_start_matches('0');
    let digits = if trimmed.is_empty() { "0" } else { trimmed };
    Some(
        digits
            .chars()
            .map(|c| DIGITS[c as usize - '0' as usize])
            .collect(),
    )
}

/// 给 UI 用：标签 → 上标字符（`1` → `¹`）。非数字标签返回 `None`。
pub fn footnote_superscript(label: &str) -> Option<String> {
    superscript(label)
}

/// 脚注定义行 `[^标签]: 正文`
fn footnote_def(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let rest = t.strip_prefix("[^")?;
    let close = rest.find("]:")?;
    let label = &rest[..close];
    if label.is_empty() {
        return None;
    }
    Some((label.to_string(), rest[close + 2..].trim().to_string()))
}

/// 文档里的定义表：标签统一小写做 key（GFM 里标签大小写不敏感）
pub fn collect_defs(src: &str) -> std::collections::HashMap<String, String> {
    let mut defs = std::collections::HashMap::new();
    let mut in_fence = false;
    for line in src.lines() {
        let t = line.trim_end_matches('\r').trim_start();
        if t.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if footnote_def(line).is_some() {
            continue;
        }
        if let Some((label, url)) = link_def(line) {
            defs.entry(label.to_lowercase()).or_insert(url);
        }
    }
    defs
}

/// 把一行表格拆成单元格：去掉首尾竖线，再按 `|` 切。
fn split_row(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').map(|c| c.trim().to_string()).collect()
}

/// 分隔行：每个单元格是 `---` / `:--` / `--:` / `:-:` 这种。
fn is_separator_row(line: &str) -> bool {
    if !line.contains('-') {
        return false;
    }
    let cells = split_row(line);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let c = c.trim_start_matches(':').trim_end_matches(':').trim();
            !c.is_empty() && c.chars().all(|ch| ch == '-')
        })
}

fn looks_like_table(line: &str, next: Option<&str>) -> bool {
    line.contains('|') && next.map(is_separator_row).unwrap_or(false)
}

fn align_of_cell(cell: &str) -> crate::model::Align {
    let c = cell.trim();
    match (c.starts_with(':'), c.ends_with(':')) {
        (true, true) => crate::model::Align::Center,
        (false, true) => crate::model::Align::Right,
        _ => crate::model::Align::Left,
    }
}

/// 吃掉整张表（表头 + 分隔行 + 数据行），返回网格与原始源码。
///
/// 原始源码带上结尾换行，和代码块一致；未编辑时 `serialize_block` 直接原样写回，
/// 所以用户怎么写（对齐用的空格、有没有首尾竖线）都会保留。
fn consume_table<'a, I>(
    header: &str,
    lines: &mut std::iter::Peekable<I>,
) -> (crate::model::Table, String)
where
    I: Iterator<Item = &'a str>,
{
    let mut raw = String::new();
    raw.push_str(header);
    raw.push('\n');

    let header_cells = split_row(header);
    let sep = lines.next().unwrap_or("");
    raw.push_str(sep);
    raw.push('\n');
    let aligns: Vec<crate::model::Align> =
        split_row(sep).iter().map(|c| align_of_cell(c)).collect();

    let mut rows: Vec<Vec<String>> = Vec::new();
    while let Some(next) = lines.peek() {
        let t = next.trim();
        // 空行、列表、标题这些都不是表格行：表格到此为止
        if t.is_empty() || !t.contains('|') {
            break;
        }
        raw.push_str(next);
        raw.push('\n');
        rows.push(split_row(next));
        lines.next();
    }

    (
        crate::model::Table {
            aligns,
            header: header_cells,
            rows,
        },
        raw,
    )
}

fn split_prefix(line: &str) -> (BlockKind, &str) {
    let t = line.trim_start();

    if let Some(rest) = t.strip_prefix("###### ") {
        return (BlockKind::Heading(6), rest);
    }
    for (marker, level) in [
        ("##### ", 5u8),
        ("#### ", 4),
        ("### ", 3),
        ("## ", 2),
        ("# ", 1),
    ] {
        if let Some(rest) = t.strip_prefix(marker) {
            return (BlockKind::Heading(level), rest);
        }
    }
    // 任务列表必须排在普通列表之前：「- [ ] x」也以 "- " 开头
    for (marker, done) in [("- [ ] ", false), ("- [x] ", true), ("- [X] ", true)] {
        if let Some(rest) = t.strip_prefix(marker) {
            return (BlockKind::Task(done), rest);
        }
    }
    if let Some(rest) = t
        .strip_prefix("- ")
        .or_else(|| t.strip_prefix("* "))
        .or_else(|| t.strip_prefix("+ "))
    {
        return (BlockKind::Bullet, rest);
    }
    // 引用可以有层：`> > x` 是两层，全部剥掉，剩下的才是正文
    if t.starts_with('>') {
        let mut rest = t;
        while let Some(r) = rest.strip_prefix("> ") {
            rest = r;
        }
        if rest.len() < t.len() {
            // `> [!note]` / `> [!warning] 自定义标题`：提示块标记行
            if let Some((kind, title)) = parse_callout(rest) {
                return (BlockKind::Callout(kind), title);
            }
            return (BlockKind::Quote, rest);
        }
    }
    // 有序列表：1. 2. …
    let digit_end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    if digit_end > 0 && digit_end < t.len() && t[digit_end..].starts_with(". ") {
        if let Ok(n) = t[..digit_end].parse::<u64>() {
            return (BlockKind::Ordered(n), &t[digit_end + 2..]);
        }
    }
    (BlockKind::Paragraph, t)
}

/// 解析提示块标记：`[!note]` / `[!warning] 自定义标题`。
///
/// 返回 `(类型, 标题文本)`；标题没写就是空串（绘制时用类型的内置名字）。
/// `[!todo]` 这类认不出的词一律返回 `None`，按普通引用处理——不吞用户的自定义写法。
pub fn parse_callout(s: &str) -> Option<(CalloutKind, &str)> {
    let rest = s.strip_prefix("[!")?;
    let close = rest.find(']')?;
    let kind = CalloutKind::parse(&rest[..close])?;
    let tail = &rest[close + 1..];
    // `[!note]正文` 不算标记（中间必须有空格或直接换行结束），避免误伤 `[!note]x`
    if tail.is_empty() {
        // 没写标题就用类型名当标题：空标题的提示块看起来就是一根光秃秃的竖条，
        // 而且空文本的块在排版里没有可见高度，标题会被下一行压住
        return Some((kind, kind.title()));
    }
    let title = tail.strip_prefix(' ')?;
    let title = title.trim();
    Some((
        kind,
        if title.is_empty() {
            kind.title()
        } else {
            title
        },
    ))
}

/// 提示块显示用的标题：用户写了就用用户的，没写用类型名。
pub fn callout_title(block: &Block) -> String {
    match block.kind {
        BlockKind::Callout(k) => {
            let t = block.text.trim();
            if t.is_empty() {
                k.title().to_string()
            } else {
                t.to_string()
            }
        }
        _ => String::new(),
    }
}

/// 引用层数：`> a` 是 1，`> > a` 是 2。不是引用行返回 0。
/// 引用没有单独的层级字段，复用 `Block::indent` 表示「去掉最外层还剩几层」，
/// 这样排版、`markers` 平移、`Tab`/`Shift+Tab` 全部白拿，不用再造一套。
pub fn quote_depth(line: &str) -> u8 {
    let t = line.trim_start();
    if !t.starts_with('>') {
        return 0;
    }
    let mut n = 0u8;
    let mut rest = t;
    while let Some(r) = rest.strip_prefix("> ") {
        rest = r;
        n = n.saturating_add(1);
    }
    n.max(if rest.len() < t.len() { 1 } else { 0 })
}

/// 行首缩进折算成嵌套层数：每 2 个空格算一级（4 空格缩进因此落在第 2 级，
/// 层级更疏但顺序不变），一个 `Tab` 算 2 个空格。最多 6 级——再深就没地方放正文了。
pub fn indent_level(line: &str) -> u8 {
    let mut cols = 0usize;
    for c in line.chars() {
        match c {
            ' ' => cols += 1,
            '\t' => cols += 2,
            _ => break,
        }
    }
    (cols / 2).min(6) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic_inline() {
        let i = parse("a**b**c");
        assert_eq!(i.text, "abc");
        assert_eq!(i.runs.len(), 3);
        assert!(i.runs[1].style.bold);
    }

    #[test]
    fn parse_nested_bold_italic() {
        let i = parse("***x***");
        assert_eq!(i.text, "x");
        assert!(i.runs[0].style.bold && i.runs[0].style.italic);
    }

    #[test]
    fn code_span_swallows_markers() {
        let i = parse("`a**b**`");
        assert_eq!(i.text, "a**b**");
        assert!(i.runs[0].style.code);
    }

    #[test]
    fn roundtrip_through_model() {
        let inline = parse("前**粗体**后`code`");
        let mut b = Block::new(1, BlockKind::Paragraph, inline.text);
        b.runs = inline.runs;
        let md = serialize_block(&b);
        let back = parse(&md);
        assert_eq!(back.text, "前粗体后code");
        assert_eq!(back.runs.len(), b.runs.len());
    }

    #[test]
    fn link_becomes_text_plus_span() {
        let i = parse("看[官方文档](https://example.com/a?b=1)吧");
        assert_eq!(i.text, "看官方文档吧");
        assert_eq!(i.links.len(), 1);
        let l = &i.links[0];
        assert_eq!(&i.text[l.start..l.end], "官方文档");
        assert_eq!(l.href, "https://example.com/a?b=1");
    }

    #[test]
    fn link_roundtrips_through_model() {
        let inline = parse("前[a b](https://x.dev)后");
        let mut b = Block::new(1, BlockKind::Paragraph, inline.text.clone());
        b.runs = inline.runs;
        b.links = inline.links;
        let md = serialize_block(&b);
        assert_eq!(md, "前[a b](https://x.dev)后");
        // 再解析一次，区间应该还在同一个位置
        let back = parse(&md);
        assert_eq!(back.links.len(), 1);
        assert_eq!(&back.text[back.links[0].start..back.links[0].end], "a b");
    }

    #[test]
    fn link_label_is_taken_literally() {
        // 链接文字里不再解析强调：`**` 原样留在文字里，写法往返一致
        let inline = parse("[a**b**c](https://x.dev)");
        assert_eq!(inline.text, "a**b**c");
        let mut b = Block::new(1, BlockKind::Paragraph, inline.text);
        b.runs = inline.runs;
        b.links = inline.links;
        assert_eq!(serialize_block(&b), "[a**b**c](https://x.dev)");
    }

    #[test]
    fn link_with_title_keeps_only_url() {
        let i = parse("[a](https://x.dev \"标题\")");
        assert_eq!(i.links[0].href, "https://x.dev");
    }

    #[test]
    fn broken_link_syntax_falls_back_to_plain_text() {
        let i = parse("[没有目标] 和 [空]()");
        assert!(i.links.is_empty());
        assert_eq!(i.text, "[没有目标] 和 [空]()");
    }

    #[test]
    fn reference_link_resolves_through_document_defs() {
        let src = "看[官方文档][doc]吧\n\n[doc]: https://example.com/ref\n";
        let v = parse_document(src);
        let i = &v[0].1;
        assert_eq!(i.text, "看官方文档吧", "标签和括号要从可见文字里吃掉");
        assert_eq!(i.links.len(), 1);
        assert_eq!(i.links[0].href, "https://example.com/ref");
        assert_eq!(i.links[0].kind, LinkKind::Reference("doc".into()));
        assert_eq!(v[2].0, BlockKind::LinkDef, "定义行单独成块、不绘制");
    }

    #[test]
    fn image_alt_survives_round_trip() {
        // 块级图片：编辑过 URL（source 已丢）后写回仍要带上 alt
        let mut b = crate::model::Block::new(1, BlockKind::Image, "./images/a.png");
        b.image_alt = "封面".to_string();
        assert_eq!(serialize_block(&b), "![封面](./images/a.png)");

        // 行内图片同理
        let i = parse("见 ![插图](b.png) 一张");
        assert_eq!(i.images.len(), 1);
        assert_eq!(i.images[0].alt, "插图");
        let mut b = crate::model::Block::new(2, BlockKind::Paragraph, i.text);
        b.runs = i.runs;
        b.images = i.images;
        assert_eq!(serialize_block(&b), "见 ![插图](b.png) 一张");
    }

    #[test]
    fn unknown_reference_label_stays_literal_text() {
        let i = parse("[没有定义][nope]");
        assert!(i.links.is_empty());
        assert_eq!(i.text, "[没有定义][nope]");
    }

    #[test]
    fn bare_url_becomes_a_link_without_changing_text() {
        let i = parse("见 https://example.com/a?b=1 这段");
        assert_eq!(i.text, "见 https://example.com/a?b=1 这段");
        assert_eq!(i.links.len(), 1);
        assert_eq!(i.links[0].href, "https://example.com/a?b=1");
        assert_eq!(i.links[0].kind, LinkKind::Bare);
        assert_eq!(
            &i.text[i.links[0].start..i.links[0].end],
            "https://example.com/a?b=1"
        );
    }

    #[test]
    fn wiki_link_keeps_name_as_visible_text() {
        let i = parse("参见 [[项目约定]] 和 [[文档/索引]] 两篇");
        assert_eq!(i.text, "参见 项目约定 和 文档/索引 两篇", "双方括号要吃掉");
        assert_eq!(i.links.len(), 2);
        assert_eq!(i.links[0].href, "项目约定");
        assert_eq!(i.links[0].kind, LinkKind::Wiki);
        assert_eq!(&i.text[i.links[0].start..i.links[0].end], "项目约定");
        assert_eq!(i.links[1].href, "文档/索引");
    }

    #[test]
    fn wiki_link_supports_alias() {
        // `[[目标|显示文字]]`：文字里放别名，href 存目标；写回要还原成同一形状
        let i = parse("见 [[02-旧桥|那座桥]] 一页");
        assert_eq!(i.text, "见 那座桥 一页");
        assert_eq!(i.links.len(), 1);
        assert_eq!(i.links[0].href, "02-旧桥");
        assert_eq!(&i.text[i.links[0].start..i.links[0].end], "那座桥");
        let b = crate::model::Block {
            kind: BlockKind::Paragraph,
            text: i.text,
            runs: i.runs,
            links: i.links,
            ..crate::model::Block::new(1, BlockKind::Paragraph, "")
        };
        assert_eq!(serialize_block(&b), "见 [[02-旧桥|那座桥]] 一页");
    }

    #[test]
    fn wiki_link_round_trips_through_serialize() {
        // 写回必须还是 `[[名字]]`，不能退化成 `[名字](名字)`
        let block = crate::model::Block::new(1, BlockKind::Paragraph, "");
        let (kind, inline, _) = parse_document("看 [[约定]] 一眼\n").remove(0);
        let b = crate::model::Block {
            kind,
            text: inline.text,
            runs: inline.runs,
            links: inline.links,
            ..block
        };
        assert_eq!(serialize_block(&b), "看 [[约定]] 一眼");
    }

    #[test]
    fn broken_wiki_syntax_stays_literal() {
        // 没闭合、空名、嵌套方括号：都不当双链，原样显示
        for src in ["[[没闭合", "[[]]", "[[a[b]]"] {
            let i = parse(src);
            assert!(i.links.is_empty(), "{src} 不该解析成双链：{:?}", i.links);
        }
        // 行内代码里的 `[[x]]` 是代码，不是链接
        let i = parse("`[[x]]`");
        assert!(i.links.is_empty());
        assert_eq!(i.text, "[[x]]");
    }

    #[test]
    fn bare_url_stops_at_chinese_punctuation_and_brackets() {
        let i = parse("（见 https://a.dev/x）。");
        assert_eq!(i.links[0].href, "https://a.dev/x");
        let j = parse("(见 https://a.dev/x)");
        assert_eq!(j.links[0].href, "https://a.dev/x");
    }

    #[test]
    fn link_def_lines_roundtrip_byte_exact() {
        let src = "[doc]: https://example.com/ref\n看[官方文档][doc]\n";
        let v = parse_document(src);
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in v {
            let id = doc.alloc_id();
            let mut b = Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.links = inl.links;
            b.table = inl.table;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        assert_eq!(serialize_document(&doc), src);
    }

    #[test]
    fn reference_link_serializes_back_in_its_own_shape() {
        // 改过正文之后重新拼行，也不能把 `[t][a]` 改写成 `[t](url)`
        let mut b = Block::new(1, BlockKind::Paragraph, "看文档");
        b.runs = vec![Run {
            len: 9,
            style: Style::PLAIN,
        }];
        b.links = vec![InlineLink {
            start: 3,
            end: 9,
            href: "https://example.com/ref".into(),
            kind: LinkKind::Reference("doc".into()),
        }];
        assert_eq!(serialize_block(&b), "看[文档][doc]");
        // 裸地址：文本里本来就有地址，序列化不该再加一层括号
        let mut c = Block::new(2, BlockKind::Paragraph, "见 https://a.dev/x");
        c.runs = vec![Run {
            len: 19,
            style: Style::PLAIN,
        }];
        c.links = vec![InlineLink {
            start: 3,
            end: 19,
            href: "https://a.dev/x".into(),
            kind: LinkKind::Bare,
        }];
        assert_eq!(serialize_block(&c), "见 https://a.dev/x");
    }

    #[test]
    fn link_ghost_markers_show_brackets() {
        let mut b = Block::new(1, BlockKind::Paragraph, "看文档吧");
        b.links = vec![InlineLink {
            start: 3,
            end: 9,
            href: "https://x.dev".into(),
            kind: LinkKind::Inline,
        }];
        let g = ghost_markers(&b);
        assert_eq!(g[0], (3, "[".to_string()));
        assert_eq!(g[1], (9, "]".to_string()));
    }

    #[test]
    fn untouched_source_is_preserved() {
        let src = "*  原来的列表符号和缩进";
        let mut d = crate::model::Document {
            blocks: vec![],
            ..Default::default()
        };
        let (kind, inline, raw) = {
            let mut v = parse_document(src);
            v.remove(0)
        };
        let mut b = Block::new(1, kind, inline.text);
        b.runs = inline.runs;
        b.source = Some(raw);
        d.blocks.push(b);
        // 单个块写入时会补一个行尾换行，内容本身完全不动
        assert_eq!(serialize_document(&d), format!("{src}\n"));
    }

    #[test]
    fn raw_blocks_never_lose_a_byte() {
        // 三种「我们认不出的扩展语法」：容器围栏、HTML 注释块、MkDocs 提示块标题行。
        // 要求：①识别成 Raw ②整篇 parse→serialize 逐字节相同（哪怕里面有 **粗体**、__下划线__、
        // 行内 `码`、4 空格缩进这些平时会被规整的写法）。
        let src = concat!(
            "# 标题\n",
            "\n",
            ":::note 别动我\n",
            "下面是 **粗体** 和 __下划线__ 和 `码`，还有 *  奇怪   空格\n",
            "    - 缩进四格的伪代码\n",
            ":::\n",
            "\n",
            "<!-- 这段注释\n",
            "     多行、带 3 个空格缩进，也一个字不许改 -->\n",
            "\n",
            "!!! warning \"注意\"\n",
            "    提示正文照常当 Markdown 解析\n",
            "\n",
            "正文\n",
        );
        let blocks = parse_document(src);
        let raws: Vec<&str> = blocks
            .iter()
            .filter(|(k, _, _)| *k == BlockKind::Raw)
            .map(|(_, _, raw)| raw.as_str())
            .filter(|raw| !raw.is_empty()) // 提示块后面那一行空行也会被它吞进来，等价于空段落，忽略
            .collect();
        assert_eq!(
            raws,
            vec![
                ":::note 别动我",
                "下面是 **粗体** 和 __下划线__ 和 `码`，还有 *  奇怪   空格",
                "    - 缩进四格的伪代码",
                ":::",
                "<!-- 这段注释",
                "     多行、带 3 个空格缩进，也一个字不许改 -->",
                "!!! warning \"注意\"",
                "    提示正文照常当 Markdown 解析",
            ],
            "原文块没被完整收进来：{raws:?}"
        );

        let mut d = crate::model::Document::default();
        for (kind, inline, raw) in parse_document(src) {
            let id = d.alloc_id();
            let mut b = Block::new(id, kind, inline.text);
            b.runs = inline.runs;
            b.source = Some(raw);
            d.blocks.push(b);
        }
        assert_eq!(serialize_document(&d), src, "原文块没有逐字节写回");
    }

    #[test]
    fn raw_block_survives_edit_regeneration() {
        // 编辑过（source 被清掉）之后，Raw 仍然按原文输出，不会掉成段落去规整标记
        let mut b = Block::new(1, BlockKind::Raw, ":::note 改过的标题");
        b.touch();
        assert_eq!(serialize_block(&b), ":::note 改过的标题");
    }

    #[test]
    fn single_line_container_is_not_swallowing_the_rest() {
        // `::: x :::` 自己闭合，后面的正文不能被吞进原文块
        let v = parse_document("::: tip 一句话 :::\n\n正文\n");
        assert_eq!(v[0].0, BlockKind::Raw);
        assert_eq!(v[2].0, BlockKind::Paragraph);
        assert_eq!(v[2].1.text, "正文");
    }

    #[test]
    fn blank_lines_roundtrip() {
        let src = "# 标题\n\n正文一\n\n正文二\n";
        let mut d = crate::model::Document::default();
        for (kind, inline, raw) in parse_document(src) {
            let id = d.alloc_id();
            let mut b = Block::new(id, kind, inline.text);
            b.runs = inline.runs;
            b.source = Some(raw);
            d.blocks.push(b);
        }
        assert_eq!(serialize_document(&d), src);
    }

    #[test]
    fn edited_block_regenerates() {
        let mut b = Block::new(1, BlockKind::Bullet, "x");
        b.source = Some("* x".into());
        b.touch();
        assert_eq!(serialize_block(&b), "- x");
    }

    #[test]
    fn image_line_becomes_image_block_and_roundtrips() {
        let src = "# 标题\n\n![截图](./shot.png)\n\n正文\n";
        let v = parse_document(src);
        let (kind, inline, raw) = &v[2];
        assert_eq!(*kind, BlockKind::Image);
        assert_eq!(inline.text, "./shot.png");
        assert_eq!(raw, "![截图](./shot.png)");

        // 未编辑：原样写回，alt 不丢
        let mut b = Block::new(1, BlockKind::Image, "./shot.png");
        b.source = Some(raw.clone());
        assert_eq!(serialize_block(&b), "![截图](./shot.png)");

        // 编辑后（source 被清掉）：结构化重生成，路径保住
        b.touch();
        assert_eq!(serialize_block(&b), "![](./shot.png)");
    }

    #[test]
    fn image_line_parser_ignores_inline_images() {
        // 行内出现的图片语法不当成块级图片
        assert!(parse_image_line("正文里 ![](a.png) 不是块").is_none());
        assert!(parse_image_line("![]()").is_none());
        assert_eq!(parse_image_line("![](a.png)"), Some(("", "a.png")));
        assert_eq!(parse_image_line("![封面](a.png)"), Some(("封面", "a.png")));
    }

    #[test]
    fn inline_image_becomes_object_char() {
        let v = parse("前文 ![](a.png) 后文");
        assert!(v.images.len() == 1);
        assert_eq!(v.images[0].url, "a.png");
        // 图片在文本里就是恰好一个字符
        assert_eq!(v.text, "前文 \u{FFFC} 后文");
        // 位置是对象字符的字节偏移
        assert_eq!(&v.text[v.images[0].pos..v.images[0].pos + 3], "\u{FFFC}");

        let mut b = Block::new(1, BlockKind::Paragraph, v.text.clone());
        b.runs = v.runs;
        b.images = v.images;
        b.touch();
        assert_eq!(serialize_inline(&b), "前文 ![](a.png) 后文");
    }

    #[test]
    fn headings_and_lists() {
        let v = parse_document("# 标题\n\n- 项目\n1. 第一\n> 引用\n```rust\nfn main(){}\n```");
        assert_eq!(v[0].0, BlockKind::Heading(1));
        assert_eq!(v[0].1.text, "标题");
        assert_eq!(v[2].0, BlockKind::Bullet);
        assert_eq!(v[3].0, BlockKind::Ordered(1));
        assert_eq!(v[4].0, BlockKind::Quote);
        assert!(matches!(v[5].0, BlockKind::CodeFence(Some(Lang::Rust))));
        assert!(v[5].1.text.contains("fn main"));
    }

    #[test]
    fn task_list_parses_both_states() {
        let v = parse_document("- [ ] 待办\n- [x] 已办\n- [X] 大写\n- 普通项");
        assert_eq!(v[0].0, BlockKind::Task(false));
        assert_eq!(v[0].1.text, "待办", "勾选框不进 text");
        assert_eq!(v[1].0, BlockKind::Task(true));
        assert_eq!(v[2].0, BlockKind::Task(true));
        assert_eq!(v[3].0, BlockKind::Bullet, "普通列表不受影响");
    }

    #[test]
    fn task_list_roundtrips_exactly() {
        let src = "- [ ] 待办\n\n- [x] 已办\n";
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in parse_document(src) {
            let id = doc.alloc_id();
            let mut b = crate::model::Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.images = inl.images;
            b.links = inl.links;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        assert_eq!(serialize_document(&doc), src, "未编辑时必须一字节不差");
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    #[test]
    fn table_parses_header_align_and_rows() {
        let src =
            "| 名称 | 值 | 备注 |\n| --- | :--: | ---: |\n| a | 1 | 长文本 |\n| b | 2 | x |\n";
        let v = parse_document(src);
        assert_eq!(v.len(), 1, "整张表是一个块");
        assert_eq!(v[0].0, BlockKind::Table);
        let t = v[0].1.table.as_ref().expect("网格要解出来");
        assert_eq!(t.header, vec!["名称", "值", "备注"]);
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.cell(1, 0), "a");
        assert_eq!(t.cell(2, 2), "x");
        assert_eq!(t.align_of(0), crate::model::Align::Left);
        assert_eq!(t.align_of(1), crate::model::Align::Center);
        assert_eq!(t.align_of(2), crate::model::Align::Right);
    }

    #[test]
    fn table_source_roundtrips_byte_exact() {
        // 故意写成不对齐的样子：未编辑时必须一字节不差
        let src = "| a | b |\n|---|---|\n|1|2|\n";
        let v = parse_document(src);
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in v {
            let id = doc.alloc_id();
            let mut b = crate::model::Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.table = inl.table;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        assert_eq!(serialize_document(&doc), src);
    }

    #[test]
    fn pipe_without_separator_stays_a_paragraph() {
        let v = parse_document("a | b\n下一行");
        assert_eq!(v[0].0, BlockKind::Paragraph, "没有分隔行就不是表格");
    }

    #[test]
    fn table_serializes_from_grid_after_edit() {
        let t = crate::model::Table {
            aligns: vec![crate::model::Align::Left, crate::model::Align::Center],
            header: vec!["a".into(), "b".into()],
            rows: vec![vec!["1".into(), "2".into()]],
        };
        let s = serialize_table(&t);
        assert!(s.starts_with("| a | b |\n"));
        assert!(s.contains("| --- | :--: |"));
        assert!(s.trim_end().ends_with("| 1 | 2 |"));
        // 重新解析回来内容一致
        let back = parse_document(&(s + "\n"));
        let t2 = back[0].1.table.as_ref().unwrap();
        assert_eq!(t2.header, t.header);
        assert_eq!(t2.rows, t.rows);
    }

    #[test]
    fn table_text_is_tsv_so_offsets_are_one_dimension() {
        // 表格块的 text 就是 TSV：光标、选区、撤销全都复用正文那套坐标系
        let src = "| 名称 | 值 |\n| --- | --- |\n| a | 1 |\n| b | 2 |\n";
        let v = parse_document(src);
        assert_eq!(v[0].1.text, "名称\t值\na\t1\nb\t2");
        // TSV 里"1"在第三行第二列：字节位置能被 cell_at 还原
        let t = v[0].1.table.as_ref().unwrap();
        assert_eq!(t.to_tsv(), v[0].1.text);
    }

    #[test]
    fn edited_table_serializes_from_tsv_text() {
        // 改过 TSV 之后，写回要按新文本重建 Markdown（而不是吐旧 source）
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let v = parse_document(src);
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in v {
            let id = doc.alloc_id();
            let mut b = crate::model::Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.table = inl.table;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        let b = &mut doc.blocks[0];
        b.text.insert(0, '改');
        b.source = None;
        let out = serialize_document(&doc);
        assert!(out.starts_with("| 改a | b |"), "写回内容不对：{out}");
        assert!(out.contains("| --- | --- |"));
        assert!(out.contains("| 1 | 2 |"));
        // 再解析回来，网格拿到的是新值
        let back = parse_document(&out);
        assert_eq!(back[0].1.table.as_ref().unwrap().header[0], "改a");
    }

    #[test]
    fn footnote_ref_becomes_superscript_and_survives_roundtrip() {
        let inl = parse("正文[^1]和[^12]");
        // 标记吃掉，只留上标字符
        assert_eq!(inl.text, "正文\u{00b9}和\u{00b9}\u{00b2}");
        assert_eq!(inl.footnotes.len(), 2);
        assert_eq!(inl.footnotes[0], (6, 8, "1".to_string()));
        // 原文不丢：按原写法吐回去
        let mut doc = crate::model::Document::default();
        let id = doc.alloc_id();
        let mut b = crate::model::Block::new(id, BlockKind::Paragraph, inl.text);
        b.runs = inl.runs;
        b.footnotes = inl.footnotes;
        doc.blocks.push(b);
        assert_eq!(serialize_document(&doc), "正文[^1]和[^12]\n");
    }

    #[test]
    fn footnote_def_line_becomes_invisible_block_and_roundtrips() {
        let src = "正文[^a]\n\n[^a]: 说明文字\n";
        let v = parse_document(src);
        let kinds: Vec<_> = v.iter().map(|(k, _, _)| *k).collect();
        assert!(kinds.contains(&BlockKind::FootnoteDef));
        // 定义行不能被当成引用式链接的定义
        assert!(collect_defs(src).is_empty());
        // 写回原样（定义行两侧不补空行）
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in v {
            let id = doc.alloc_id();
            let mut b = crate::model::Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.footnotes = inl.footnotes;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        assert_eq!(serialize_document(&doc), "正文[^a]\n\n[^a]: 说明文字\n");
    }

    #[test]
    fn fenced_code_block_keeps_its_closing_fence_on_write_back() {
        // 曾经写回时丢掉收尾的 ```，存一次文件代码块就把后面全吃了
        let src = "```rust\nfn a() {}\n```\n\n尾巴\n";
        let v = parse_document(src);
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in v {
            let id = doc.alloc_id();
            let mut b = crate::model::Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        assert_eq!(serialize_document(&doc), src);
    }

    #[test]
    fn indented_code_block_becomes_fence_and_roundtrips() {
        let src = "举个例子：\n\n    fn main() {\n        println!(\"hi\");\n    }\n\n后面一段\n";
        let v = parse_document(src);
        let kinds: Vec<_> = v.iter().map(|(k, _, _)| *k).collect();
        assert!(kinds.contains(&BlockKind::CodeFence(None)));
        let code = v
            .iter()
            .find(|(k, _, _)| *k == BlockKind::CodeFence(None))
            .unwrap();
        assert_eq!(code.1.text, "fn main() {\n    println!(\"hi\");\n}\n");
        // 一字节不差写回
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in v {
            let id = doc.alloc_id();
            let mut b = crate::model::Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        assert_eq!(serialize_document(&doc), src);
    }

    #[test]
    fn math_block_parses_and_roundtrips() {
        let src = "下面这个恒等式\n\n$$\n\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}\n$$\n\n说完。\n";
        let v = parse_document(src);
        let math = v
            .iter()
            .find(|(k, _, _)| *k == BlockKind::Math)
            .expect("应当解析出公式块");
        assert_eq!(math.1.text, "\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}");
        // 一字节不差写回（`source` 保留原样，换行也不会被改）
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in v {
            let id = doc.alloc_id();
            let mut b = crate::model::Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        assert_eq!(serialize_document(&doc), src);
    }

    #[test]
    fn single_line_math_becomes_block() {
        let v = parse_document("$$x^2 + y^2$$\n");
        assert_eq!(v[0].0, BlockKind::Math);
        assert_eq!(v[0].1.text, "x^2 + y^2");
    }

    #[test]
    fn edited_math_block_regenerates_its_dollar_fences() {
        // 编辑过的块 `source` 没了，必须自己长回 `$$`
        let mut doc = crate::model::Document::default();
        let id = doc.alloc_id();
        doc.blocks
            .push(crate::model::Block::new(id, BlockKind::Math, "a+b"));
        assert_eq!(serialize_document(&doc), "$$\na+b\n$$\n");
    }

    #[test]
    fn nested_list_item_is_not_treated_as_indented_code() {
        let v = parse_document("- a\n    - b\n");
        assert!(
            v.iter()
                .all(|(k, _, _)| !matches!(k, BlockKind::CodeFence(_)))
        );
    }

    #[test]
    fn nested_quote_keeps_depth_and_writes_back() {
        let src = "> 外层\n> > 内层\n";
        let blocks = super::parse_document(src);
        let kinds: Vec<_> = blocks.iter().map(|(k, _, _)| *k).collect();
        assert_eq!(kinds, vec![BlockKind::Quote, BlockKind::Quote]);
        // 两层只剥前缀，正文干净
        assert_eq!(blocks[1].1.text, "内层");
        assert_eq!(super::quote_depth("> > 内层"), 2);
        assert_eq!(super::quote_depth("> 外层"), 1);
        assert_eq!(super::quote_depth("普通段落"), 0);

        // 编辑过的引用：按 indent 重新长 `> `
        let mut doc = crate::model::Document::default();
        let id = doc.alloc_id();
        let mut b = crate::model::Block::new(id, BlockKind::Quote, "内层");
        b.indent = 1;
        assert_eq!(super::serialize_block(&b), "> > 内层");
    }

    #[test]
    fn bare_www_and_mailto_links() {
        let i = super::parse("看 www.example.com 和 mailto:a@b.com 两处");
        assert_eq!(i.links.len(), 2);
        // 显示文字保持原样，打开地址补全
        assert!(i.text.contains("www.example.com"));
        assert_eq!(i.links[0].href, "https://www.example.com");
        assert_eq!(i.links[1].href, "mailto:a@b.com");
        assert_eq!(i.links[0].kind, LinkKind::Bare);
    }

    #[test]
    fn indent_level_counts_two_spaces_per_level() {
        assert_eq!(indent_level("- a"), 0);
        assert_eq!(indent_level("  - a"), 1);
        assert_eq!(indent_level("    - a"), 2);
        assert_eq!(indent_level("\t- a"), 1);
        assert_eq!(indent_level("                              - a"), 6);
        assert_eq!(indent_level("普通段落"), 0);
    }

    #[test]
    fn edited_nested_item_writes_its_indent_back() {
        // 改过正文的块 source 没了，缩进得从 `indent` 重新长出来
        let mut doc = crate::model::Document::default();
        let id = doc.alloc_id();
        let mut b = crate::model::Block::new(id, BlockKind::Bullet, "子项");
        b.indent = 2;
        doc.blocks.push(b);
        assert_eq!(serialize_document(&doc), "    - 子项\n");
    }

    #[test]
    fn tight_list_roundtrips_without_gaining_blank_lines() {
        let src = "- a\n- b\n\n1. x\n2. y\n";
        let v = parse_document(src);
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in v {
            let id = doc.alloc_id();
            let mut b = crate::model::Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        assert_eq!(serialize_document(&doc), src);
    }

    #[test]
    fn edited_footnote_def_keeps_its_label_when_written_back() {
        let v = parse_document("[^7]: 旧说明\n");
        let mut doc = crate::model::Document::default();
        for (kind, inl, raw) in v {
            let id = doc.alloc_id();
            let mut b = crate::model::Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.footnotes = inl.footnotes;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        let b = &mut doc.blocks[0];
        b.text.push_str("，改过了");
        // 真实编辑路径由 editor 维护 runs，这里手动补齐
        if let Some(r) = b.runs.last_mut() {
            r.len = b.text.len();
        }
        b.source = None;
        assert_eq!(serialize_document(&doc), "[^7]: 旧说明，改过了\n");
    }

    #[test]
    fn superscript_rejects_non_numeric_labels() {
        assert!(superscript("abc").is_none());
        assert_eq!(superscript("007").unwrap(), "\u{2077}");
        assert_eq!(superscript("0").unwrap(), "\u{2070}");
    }

    // ------------------------------------------------------------ 提示块（callout）

    #[test]
    fn callout_marker_becomes_its_own_block() {
        let blocks = parse_document("> [!note]\n> 正文一行\n");
        let kinds: Vec<BlockKind> = blocks.iter().map(|(k, _, _)| *k).collect();
        assert_eq!(
            kinds,
            vec![BlockKind::Callout(CalloutKind::Note), BlockKind::Quote]
        );
        // 没写标题时用类型名打底，空文本的块在排版里没有可见高度
        assert_eq!(blocks[0].1.text, "注意");
        assert_eq!(blocks[1].1.text, "正文一行");
    }

    #[test]
    fn callout_accepts_custom_title_and_any_case() {
        let blocks = parse_document("> [!Warning] 小心\n");
        assert_eq!(blocks[0].0, BlockKind::Callout(CalloutKind::Warning));
        assert_eq!(blocks[0].1.text, "小心");
    }

    #[test]
    fn unknown_callout_word_stays_a_plain_quote() {
        // 别把用户自己的 `> [!todo]` 吃掉
        let blocks = parse_document("> [!todo] 待办\n");
        assert_eq!(blocks[0].0, BlockKind::Quote);
        assert_eq!(blocks[0].1.text, "[!todo] 待办");
    }

    #[test]
    fn callout_round_trips_through_serialize() {
        let src = "> [!tip]\n> 一条建议\n";
        let blocks = parse_document(src);
        let mut doc = crate::model::Document::default();
        for (kind, inline, raw) in blocks {
            let mut b = Block::new(1, kind, inline.text);
            b.indent = 0;
            b.source = Some(raw);
            doc.blocks.push(b);
        }
        assert_eq!(serialize_document(&doc), src);
    }

    #[test]
    fn edited_callout_regenerates_its_marker() {
        // 改过正文（`source` 丢了）也要能长回 `> [!caution]`
        let mut b = Block::new(1, BlockKind::Callout(CalloutKind::Caution), "");
        b.source = None;
        assert_eq!(serialize_block(&b), "> [!caution]");
        let mut b2 = Block::new(2, BlockKind::Callout(CalloutKind::Important), "要紧");
        b2.source = None;
        assert_eq!(serialize_block(&b2), "> [!important] 要紧");
    }

    #[test]
    fn callout_title_falls_back_to_kind_name() {
        let mut b = Block::new(1, BlockKind::Callout(CalloutKind::Tip), "");
        assert_eq!(callout_title(&b), "提示");
        b.text = "看这里".to_string();
        assert_eq!(callout_title(&b), "看这里");
    }
}
