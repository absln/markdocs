//! 段落级排版 + 布局缓存。
//!
//! 这里是「百万字不卡」的关键：**段落是排版的最小单位，也是缓存的最小单位。**
//! 改一个字只需要重排那一个段落，再用 Fenwick 树更新一次高度，
//! 视口定位靠前缀和二分，代价 O(log n)，与文档总长无关。
//!
//! 度量层 [`Metrics`] 是替身：真正的字形宽度来自 cosmic-text/HarfRust 的 shaping 结果。
//! 换掉 `char_width` 的实现即可接入真实排版，缓存策略不用改。

use std::sync::Arc;

use crate::model::{Block, BlockKind, Style};

/// 行内图片行上下留白（半量在行顶）
pub const OBJ_VGAP: f32 = 10.0;
/// 行内图片与前后文字的水平间隙
pub const OBJ_HGAP: f32 = 6.0;
/// 列表每嵌套一级右移多少像素（视图层画符号/勾选框要用同一个值对齐）。
/// 18 是量出来的：再宽（22 以上）四级列表就像一排很宽的楼梯，
/// 再窄（14 以下）层级和续行缩进混在一起分不清。
pub const NEST_STEP: f32 = 18.0;

/// 真实字形宽度来源：给一个字符，返回它在当前字号下的推进宽度。
/// 视图层用平台上真实的 shaping 结果填进来（见 `markdocs-app`），
/// 核心的排版、断行、高度计算因此和屏幕上的行完全一致。
pub type MeasureFn = Arc<dyn Fn(char) -> f32 + Send + Sync>;

#[derive(Clone)]
pub struct Metrics {
    /// 正文字号（逻辑像素）
    pub font_size: f32,
    /// 行高倍数
    pub line_ratio: f32,
    /// 版心宽度
    pub max_width: f32,
    /// 块与块之间的额外间距
    pub block_gap: f32,
    /// 折行后的续行缩进（0 表示续行顶格）。续行缩进是排版参数而不是绘制偏移，
    /// 因为它会吃掉可用宽度、影响断行位置。
    pub continuation_indent: f32,
    /// 真实度量；为 None 时退回内置的近似字宽
    pub measure: Option<MeasureFn>,
    /// 中西文之间自动留空隙（盘古之白），默认开
    pub pangu: bool,
    /// 全角收尾标点（，。、；：！？）》」等）压掉一半宽度，默认开
    pub punct: bool,
    /// 整篇源码模式：围栏块不画「语言 / 折叠」头部条，正文从块顶开始。
    ///
    /// 源码模式把整份文档装成一个围栏块，要是不带这个开关，屏幕最上面会
    /// 平白多出一条写着「纯文本」的标签条。
    pub bare_code: bool,
    /// 标题左侧留给自动编号的宽度（0 = 关）。编号是装饰、不写进 `.md`，
    /// 但它占位：标题正文与光标都得跟着右移，宽度进 `Metrics` 才能一起重排。
    pub heading_gutter: f32,
}

impl std::fmt::Debug for Metrics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Metrics")
            .field("font_size", &self.font_size)
            .field("line_ratio", &self.line_ratio)
            .field("max_width", &self.max_width)
            .field("block_gap", &self.block_gap)
            .field("continuation_indent", &self.continuation_indent)
            .field("measure", &self.measure.is_some())
            .field("pangu", &self.pangu)
            .field("punct", &self.punct)
            .field("bare_code", &self.bare_code)
            .field("heading_gutter", &self.heading_gutter)
            .finish()
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Metrics {
            font_size: 17.0,
            line_ratio: 1.75,
            max_width: 760.0,
            block_gap: 14.0,
            continuation_indent: 0.0,
            measure: None,
            pangu: true,
            punct: true,
            bare_code: false,
            heading_gutter: 0.0,
        }
    }
}

impl Metrics {
    pub fn with_measure(mut self, f: impl Fn(char) -> f32 + Send + Sync + 'static) -> Self {
        self.measure = Some(Arc::new(f));
        self
    }

    pub fn line_height(&self) -> f32 {
        self.font_size * self.line_ratio
    }

    /// 单个字符的推进宽度。等宽/中文/西文分别处理。
    pub fn char_width(&self, c: char, style: Style, scale: f32) -> f32 {
        if let Some(measure) = &self.measure {
            return measure(c) * scale * if style.bold { 1.02 } else { 1.0 };
        }
        let em = self.font_size * scale;
        if style.code {
            // 等宽字体：中文按两个等宽格
            return if is_wide(c) { em * 1.05 } else { em * 0.55 };
        }
        let base = if is_wide(c) {
            em
        } else if c.is_ascii() {
            if c == ' ' {
                em * 0.28
            } else if c.is_ascii_punctuation() {
                em * 0.32
            } else {
                em * 0.52
            }
        } else {
            em * 0.62
        };
        base * style.width_factor()
    }

    /// 中西文之间自动留的那点空隙（盘古之白）。`prev` 是同一行里紧挨着的上一个字。
    ///
    /// 只在中/日/韩文字与拉丁字母数字直接相接时给，标点、空格、代码里一律不给——
    /// 那些位置本来就有视觉间隔，再加一层会显得字距散开。
    pub fn gap(&self, prev: Option<char>, c: char, style: Style) -> f32 {
        if !self.pangu || style.code {
            return 0.0;
        }
        let Some(p) = prev else { return 0.0 };
        if p == crate::model::OBJ_CHAR || c == crate::model::OBJ_CHAR {
            return 0.0;
        }
        if is_ideograph(p) != is_ideograph(c) && (is_latin_word(p) || is_latin_word(c)) {
            self.font_size * PANGU_GAP
        } else {
            0.0
        }
    }

    /// 全角收尾标点要压掉的宽度（返回**负值**，0 表示不压）。
    ///
    /// 中文正文里「，。、：；」这类标点的墨迹只占左半边，右边那半格是空白；
    /// 后面紧跟文字时压掉这半格，整段才不显得字距发虚。开引号/开括号不压
    /// （它们压的是左侧，需要移动字形本身，不是改推进宽度能解决的）。
    pub fn squeeze(&self, c: char, style: Style) -> f32 {
        if !self.punct || style.code {
            return 0.0;
        }
        if squeezable(c) {
            -self.font_size * PUNCT_SQUEEZE
        } else {
            0.0
        }
    }

    /// 带间距的推进宽度：**所有**量字宽、量光标位置的地方都必须用这一个，
    /// 否则光标会和字画在不同的位置（见 `layout.rs` 里 x_of / wrap / 表格量宽）。
    pub fn advance(&self, prev: Option<char>, c: char, style: Style, scale: f32) -> f32 {
        self.char_width(c, style, scale)
            + self.gap(prev, c, style) * scale
            + self.squeeze(c, style) * scale
    }

    /// 关掉中文排版微调的副本（中西文间距 + 标点挤压都关）。
    ///
    /// 表格单元格是**整格一次成形**再画的（不是一段段拼），加了空隙或挤压就会
    /// 让字形和按 metrics 算出来的光标位置对不上，所以表格里一律不做。
    pub fn without_pangu(&self) -> Metrics {
        Metrics {
            pangu: false,
            punct: false,
            ..self.clone()
        }
    }

    /// 标题的字号缩放
    pub fn scale_for(kind: BlockKind) -> f32 {
        match kind {
            BlockKind::Heading(1) => 1.9,
            BlockKind::Heading(2) => 1.55,
            BlockKind::Heading(3) => 1.3,
            BlockKind::Heading(4) => 1.15,
            BlockKind::Heading(_) => 1.05,
            BlockKind::CodeFence(_) => 0.9,
            _ => 1.0,
        }
    }
}

/// 盘古之白的空隙大小（em 的多少）。0.16em 在 17px 字号下约 2.7px：
/// 看得出来「分开了」，又不至于像多了个空格。
const PANGU_GAP: f32 = 0.16;

/// 标点挤压的幅度：全角标点压掉 0.25em（压掉四分之一格）。
///
/// 一开始按「压到半宽」写（0.5em），实拍发现字身本来就只用到左边的六成左右，
/// 压半格后标点几乎贴到下一个字上；0.25em 既看得出收紧，又不会挤。
const PUNCT_SQUEEZE: f32 = 0.25;

/// 收尾类全角标点：墨迹落在字身左侧，右边那半格压掉不会碰到下一个字。
fn squeezable(c: char) -> bool {
    matches!(
        c,
        '\u{3001}' | '\u{3002}'      // 、。
        | '\u{FF0C}' | '\u{FF0E}'    // ，．
        | '\u{FF1A}' | '\u{FF1B}'    // ：；
        | '\u{FF01}' | '\u{FF1F}'    // ！？
        | '\u{3009}' | '\u{300B}'    // 〉》
        | '\u{300D}' | '\u{300F}'    // 」』
        | '\u{3011}' | '\u{3015}'    // 】〕
        | '\u{3017}' | '\u{3019}'    // 〗〙
        | '\u{FF09}' | '\u{FF3D}' | '\u{FF5D}' // ）］｝
    )
}

/// 汉字/假名/谚文：这些字和拉丁字母挨着时，中间该有半个空格的距离
fn is_ideograph(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF |      // 平假名 + 片假名
        0x3400..=0x4DBF |      // 扩展 A
        0x4E00..=0x9FFF |      // 基本汉字
        0xAC00..=0xD7AF |      // 谚文音节
        0xF900..=0xFAFF |      // 兼容汉字
        0x3005..=0x3007       // 々 〆 〇
    )
}

/// 「词里的字」：字母和数字。标点、符号不算——那些位置不加空隙
fn is_latin_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c as u32, 0x00C0..=0x024F) // 带音标的拉丁字母
}

fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F |
        0x2E80..=0x303E |
        0x3041..=0x33FF |
        0x3400..=0x4DBF |
        0x4E00..=0x9FFF |
        0xA000..=0xA4CF |
        0xAC00..=0xD7A3 |
        0xF900..=0xFAFF |
        0xFE30..=0xFE6F |
        0xFF00..=0xFF60 |
        0xFFE0..=0xFFE6 |
        0x1F300..=0x1F64F |
        0x1F900..=0x1F9FF |
        0x20000..=0x3FFFF
    )
}

/// 行首禁则：这些字符不能出现在行首（排版里的「避头尾」）。
fn no_line_start(c: char) -> bool {
    matches!(
        c,
        '，' | '。'
            | '、'
            | '；'
            | '：'
            | '！'
            | '？'
            | '）'
            | '」'
            | '』'
            | '】'
            | '》'
            | '”'
            | '’'
            | ','
            | '.'
            | ';'
            | ':'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '%'
    )
}

/// 行尾禁则：这些字符不能留在行尾（避头尾的另一半）。
///
/// 开括号、开引号留在行尾，读者会以为这一行还没写完、内容在后面丢了。
fn no_line_end(c: char) -> bool {
    matches!(
        c,
        '（' | '「' | '『' | '【' | '《' | '〈' | '“' | '‘' | '(' | '[' | '{'
    )
}

/// 断点落在「不能放行尾」的字符后面时，把它一起推到下一行。
///
/// `brk` 是原断点，`line_from` 是这一行的起点。推过去会让上一行变短，
/// 但绝不能推到行首之前——那样就没有进展、排版会死循环。
fn pull_off_line_end(text: &str, line_from: usize, brk: usize) -> usize {
    let Some(last) = text[line_from..brk].chars().next_back() else {
        return brk;
    };
    if !no_line_end(last) {
        return brk;
    }
    let moved = brk - last.len_utf8();
    if moved > line_from { moved } else { brk }
}

/// 一行里的一个片段：文本段或者一个行内对象。
///
/// 图片在文本里是 `U+FFFC`，shape 的时候不能把它当字形排进去，
/// 所以一行会被切成「文本段 / 图片 / 文本段」这样的序列，
/// 每段自带自己的 x 偏移——这就是"文字和图片同一条 baseline 混排"的落地方式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    Text { start: usize, end: usize, x: f32 },
    Image { pos: usize, x: f32, w: f32, h: f32 },
}

impl Piece {
    pub fn x(&self) -> f32 {
        match self {
            Piece::Text { x, .. } => *x,
            Piece::Image { x, .. } => *x,
        }
    }
}

/// 一行：字节区间 + 宽度 + 片段。
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub width: f32,
    /// 这一行占的高度。文本行就是行高；独占一行的图片是图片显示高度。
    pub h: f32,
    pub pieces: Vec<Piece>,
}

impl Line {
    /// 整行只有一个图片片段：这一行没有可绘制的文本
    pub fn is_object(&self) -> bool {
        matches!(self.pieces.as_slice(), [Piece::Image { .. }])
    }
}

impl Default for Line {
    fn default() -> Self {
        Line {
            start: 0,
            end: 0,
            width: 0.0,
            h: 0.0,
            pieces: Vec::new(),
        }
    }
}

/// 一个段落的排版结果。
#[derive(Clone, Debug, Default)]
pub struct ParaLayout {
    pub lines: Vec<Line>,
    /// 含块间距的总高度
    pub height: f32,
    /// 最宽一行的宽度
    pub width: f32,
    /// 该段落排版时消耗的“活动标记”宽度（仅活动段落非 0）
    pub ghost_width: f32,
    /// 表格的二维几何（仅 `BlockKind::Table` 有值）
    pub table: Option<TableLayout>,
    /// 块顶到首行之间的「头部」高度（目前只有代码块有：语言标签 + 折叠按钮那条）。
    /// 绘制和命中测试都从这个值起算，别处再各自推一遍必然漂。
    pub header: f32,
    /// 行间公式的排版盒子（仅 `BlockKind::Math` 且不在编辑态时有值）
    pub math: Option<crate::math::MBox>,
    /// Mermaid 图的排版结果（仅 ```mermaid 代码块且不在编辑态时有值）
    pub diagram: Option<crate::mermaid::DBox>,
}

/// 表格的二维排版结果：列宽、行高、总行数。
///
/// 表格是唯一需要「先量后定宽」的块——每列宽度取决于该列最宽的单元格，
/// 所以必须先把整张表量一遍，再回头摆位置。这也是它单独一个结构、
/// 而不是塞进 `Line` 的原因。
#[derive(Clone, Debug, Default)]
pub struct TableLayout {
    /// 每列左沿（相对版心左沿）
    pub col_x: Vec<f32>,
    /// 每列宽度（含左右内边距）
    pub col_w: Vec<f32>,
    /// 单元格内边距
    pub pad: f32,
    /// 单行高度（单元格只有一行文字时就是这个高度）
    pub row_h: f32,
    /// 每行高度（行内可能有多行文字，所以一行一值）
    pub row_hs: Vec<f32>,
    /// 每行顶（相对块顶），`row_y[i]` 到 `row_y[i] + row_hs[i]` 是第 i 行的范围
    pub row_y: Vec<f32>,
    /// 单元格内一行的行高
    pub cell_lh: f32,
    /// 文字上下留白（单行行高比文字高出来的部分，上下各一半）
    pub vpad: f32,
    /// 总行数（含表头）
    pub rows: usize,
    /// 表格总宽（= 各列宽之和）
    pub width: f32,
    /// 每格的排版（文字已剥掉行内标记、超宽已折行）。
    /// 只在渲染里用，模型里存的仍是完整 TSV。
    pub cells: Vec<Vec<CellLayout>>,
}

impl TableLayout {
    /// 单元格文字的左沿：按对齐方式在列内偏移，已算好内边距。
    pub fn text_x(&self, col: usize, align: crate::model::Align, text_w: f32) -> f32 {
        let x = self.col_x.get(col).copied().unwrap_or(0.0);
        let w = self.col_w.get(col).copied().unwrap_or(0.0) - 2.0 * self.pad;
        x + self.pad
            + match align {
                crate::model::Align::Left => 0.0,
                crate::model::Align::Center => ((w - text_w) * 0.5).max(0.0),
                crate::model::Align::Right => (w - text_w).max(0.0),
            }
    }

    /// 块内 y（相对块顶）→ 行号
    pub fn row_of_y(&self, y: f32) -> usize {
        if self.row_y.is_empty() {
            return 0;
        }
        let mut row = 0usize;
        for (i, top) in self.row_y.iter().enumerate() {
            if y >= *top {
                row = i;
            } else {
                break;
            }
        }
        row.min(self.rows.saturating_sub(1))
    }

    /// 块内 y → 行顶（光标那一格要从行顶加上行内偏移）
    pub fn row_top(&self, row: usize) -> f32 {
        self.row_y.get(row).copied().unwrap_or(0.0)
    }

    /// TSV 里的字节偏移 → (行, 列, 单元格内偏移)。
    ///
    /// TSV 是「`\t` 分列、`\n` 分行」的扁平文本，所以这只是一次线性扫描——
    /// 表格的光标、选区、撤销因此全都能沿用正文那一套，不需要第二套坐标系统。
    pub fn cell_at(tsv: &str, byte: usize) -> (usize, usize, usize) {
        let byte = byte.min(tsv.len());
        let (mut row, mut col, mut start) = (0usize, 0usize, 0usize);
        for (i, ch) in tsv.char_indices() {
            if i >= byte {
                break;
            }
            match ch {
                '\t' => {
                    col += 1;
                    start = i + 1;
                }
                '\n' => {
                    row += 1;
                    col = 0;
                    start = i + 1;
                }
                _ => {}
            }
        }
        (row, col, byte - start)
    }

    /// 单元格内的文本：给定 (行, 列) 从 TSV 里取。返回 (起点字节, 文本)。
    pub fn cell_text(tsv: &str, row: usize, col: usize) -> (usize, &str) {
        let mut line_start = 0usize;
        for (i, line) in tsv.split('\n').enumerate() {
            if i == row {
                let mut cell_start = line_start;
                for (c, cell) in line.split('\t').enumerate() {
                    if c == col {
                        return (cell_start, cell);
                    }
                    cell_start += cell.len() + 1;
                }
                // 列超出：落在行尾
                return (line_start + line.len(), "");
            }
            line_start += line.len() + 1;
        }
        (tsv.len(), "")
    }

    /// 命中测试：给定块内 x、行号、行内 y（相对行顶），返回 TSV 里的字节偏移。
    ///
    /// 表格里所有文本都左对齐参与命中（对齐只影响绘制），否则点在居中/右对齐的
    /// 单元格里会在视觉位置左右跳。返回的是**源字节**（TSV 里那段带 `**` 的原文），
    /// 因为光标、选区、撤销都在源坐标上工作。
    pub fn byte_at(
        &self,
        tsv: &str,
        row: usize,
        y_in_row: f32,
        x: f32,
        metrics: &crate::layout::Metrics,
    ) -> usize {
        let metrics = &metrics.without_pangu();
        // 先定列：点在列间隙里就归到左边那一列
        let mut col = 0usize;
        for (i, cx) in self.col_x.iter().enumerate() {
            if x >= *cx {
                col = i;
            } else {
                break;
            }
        }
        let (cell_start, cell_src) = Self::cell_text(tsv, row, col);
        let Some(cell) = self.cell(row, col) else {
            // 没有排版结果（理论上不会有）：退回行尾
            return cell_start + cell_src.len();
        };
        // 行内 y → 第几行文字
        let li = if cell.lines.is_empty() {
            0
        } else {
            (((y_in_row - self.vpad) / self.cell_lh.max(1.0)) as usize)
                .min(cell.lines.len().saturating_sub(1))
        };
        let inner = (x - self.col_x.get(col).copied().unwrap_or(0.0) - self.pad).max(0.0);
        let line = match cell.lines.get(li) {
            Some(l) => l,
            None => return cell_start,
        };
        let mut acc = 0.0f32;
        let mut plain = line.start;
        let mut pv: Option<char> = None;
        for span in &line.spans {
            for ch in span.text.chars() {
                let w = metrics.advance(pv, ch, span.style, 1.0);
                pv = Some(ch);
                if acc + w * 0.5 > inner {
                    let src = cell.src_of.get(plain).copied().unwrap_or(plain);
                    return cell_start + src;
                }
                acc += w;
                plain += ch.len_utf8();
            }
        }
        let src = cell.src_of.get(plain).copied().unwrap_or(plain);
        cell_start + src
    }

    /// 取某一格的排版
    pub fn cell(&self, row: usize, col: usize) -> Option<&CellLayout> {
        self.cells.get(row).and_then(|r| r.get(col))
    }

    /// 光标在单元格里的位置：(相对块顶的 y, 相对版心左沿的 x)。
    ///
    /// `src_off` 是单元格内的**源**字节偏移（含 `**`），内部先折算成纯文本偏移，
    /// 因为排版看到的是剥掉标记之后的字。
    pub fn caret_in_cell(
        &self,
        row: usize,
        col: usize,
        src_off: usize,
        metrics: &crate::layout::Metrics,
        align: crate::model::Align,
    ) -> (f32, f32) {
        let metrics = &metrics.without_pangu();
        let (mut dy, mut w) = (self.vpad, 0.0);
        if let Some(cell) = self.cell(row, col) {
            let plain = cell.plain_of(src_off);
            let (li, lx) = caret_in_lines(cell, plain, metrics);
            dy = self.vpad + li as f32 * self.cell_lh;
            w = lx;
        }
        let x = self.text_x(col, align, w) + w;
        (self.row_top(row) + dy, x)
    }
}

/// 单元格里某个纯文本字节的落点：(第几行, 这一行里的 x)
fn caret_in_lines(cell: &CellLayout, plain_off: usize, metrics: &Metrics) -> (usize, f32) {
    for (i, line) in cell.lines.iter().enumerate() {
        let mut acc = 0.0f32;
        let mut at = line.start;
        let mut pv: Option<char> = None;
        for span in &line.spans {
            for ch in span.text.chars() {
                if at + ch.len_utf8() > plain_off {
                    return (i, acc);
                }
                acc += metrics.advance(pv, ch, span.style, 1.0);
                pv = Some(ch);
                at += ch.len_utf8();
            }
        }
        // 折行点那个位置只有一个光标：画在下一行行首（和按方向键过来的观感一致）
        if cell
            .lines
            .get(i + 1)
            .map(|n| plain_off < n.start)
            .unwrap_or(true)
        {
            return (i, acc);
        }
    }
    let last = cell.lines.len().saturating_sub(1);
    (last, cell.lines.get(last).map(|l| l.w).unwrap_or(0.0))
}

impl ParaLayout {
    /// 给定字节偏移，返回 (行号, 行内 x, 行顶 y)。
    pub fn locate(&self, byte: usize, metrics: &Metrics, kind: BlockKind) -> (usize, f32, f32) {
        let _ = metrics;
        let _ = kind;
        let mut y = 0.0f32;
        for (i, line) in self.lines.iter().enumerate() {
            if byte <= line.end || i + 1 == self.lines.len() {
                return (i, 0.0, y);
            }
            y += line.h;
        }
        (0, 0.0, 0.0)
    }

    /// 块内某字节的行内 x（逐字累加宽度）。
    /// 上下移动用得上：换行后要在目标行找回同一个 x。
    pub fn x_of(&self, byte: usize, block: &Block, metrics: &Metrics) -> f32 {
        let scale = Metrics::scale_for(block.kind);
        let style = if matches!(block.kind, BlockKind::CodeFence(_)) {
            Style {
                code: true,
                ..Style::PLAIN
            }
        } else {
            Style::PLAIN
        };
        let mut x = 0.0f32;
        let mut i = 0usize;
        let mut pv: Option<char> = None;
        for ch in block.text.chars() {
            let next = i + ch.len_utf8();
            if next > byte {
                break;
            }
            // 图片在文本里占一个 U+FFFC，宽度按它自己的显示宽度算
            if ch == crate::model::OBJ_CHAR {
                if let Some(im) = block.images.iter().find(|im| im.pos == i) {
                    let (iw, _) = im
                        .size
                        .unwrap_or((metrics.max_width, metrics.max_width * 0.5));
                    x += metrics.max_width.min(iw) + OBJ_HGAP;
                    i = next;
                    pv = Some(ch);
                    continue;
                }
            }
            x += metrics.advance(pv, ch, style, scale);
            pv = Some(ch);
            i = next;
        }
        x
    }

    /// 行内 x → 该行最近的字节边界（x 是行内相对坐标，左右两边取更近的那个）。
    pub fn byte_at_x(&self, line: usize, target: f32, block: &Block, metrics: &Metrics) -> usize {
        let Some(l) = self.lines.get(line) else {
            return block.text.len();
        };
        // x_of 给的是块内绝对 x，这里要换成相对于本行行首的偏移
        let base = self.x_of(l.start, block, metrics);
        let mut best = l.start;
        let mut best_d = f32::MAX;
        let mut byte = l.start;
        loop {
            let d = ((self.x_of(byte, block, metrics) - base) - target).abs();
            if d < best_d {
                best_d = d;
                best = byte;
            }
            if byte >= l.end {
                break;
            }
            // 行的字节区间可能比当前文本长（排版结果还没跟着改动手势刷新），越界就停在本行末端
            byte = match block.text.get(byte..).and_then(|s| s.chars().next()) {
                Some(c) => byte + c.len_utf8(),
                None => break,
            };
        }
        best
    }

    /// 某字节在它所在行里的相对 x（配合 `byte_at_x` 使用）。
    pub fn x_in_line(&self, byte: usize, block: &Block, metrics: &Metrics) -> f32 {
        let (line, _, _) = self.locate(byte, metrics, block.kind);
        let start = self.lines.get(line).map(|l| l.start).unwrap_or(0);
        self.x_of(byte, block, metrics) - self.x_of(start, block, metrics)
    }
}

/// 表格单元格里的一段：文字 + 它的行内样式（`**粗**` 的标记已经剥掉）
#[derive(Clone, Debug)]
pub struct CellSpan {
    pub text: String,
    pub style: Style,
}

/// 单元格里的一行（折行之后的）
#[derive(Clone, Debug, Default)]
pub struct CellLine {
    pub spans: Vec<CellSpan>,
    /// 这一行的文字宽度（不含内边距），对齐时用
    pub w: f32,
    /// 这一行第一个字符在单元格纯文本里的字节偏移（折行点落光标要用）
    pub start: usize,
}

/// 一个单元格的排版结果
#[derive(Clone, Debug, Default)]
pub struct CellLayout {
    pub lines: Vec<CellLine>,
    /// 文字块总高 = 行数 × 行高
    pub h: f32,
    /// 纯文本字节 → 源字节（TSV 里那段带 `**` 的原文）。
    /// 长度 = 纯文本字节数 + 1；光标、命中都要靠它从「看到的字」回到「模型里的字节」。
    pub src_of: Vec<usize>,
}

impl CellLayout {
    /// 源字节 → 纯文本字节。标记字符（`**`、`~~`、`](url)`）落在两个纯字符之间时，
    /// 归到它前面那个纯字符之后——光标停在标记内部和停在标记末尾，视觉位置本来就该一样。
    pub fn plain_of(&self, src_off: usize) -> usize {
        let plain_len = self.src_of.len().saturating_sub(1);
        // 有多少个纯文本字节的源位置在光标之前，光标就在纯文本的哪个位置。
        // 例：`**a**b` 的 src_of = [2, 5, 6]，源偏移 3（`a` 之后）→ 1
        self.src_of.partition_point(|&s| s < src_off).min(plain_len)
    }
}

/// 表格排版：两遍走法——先把每列量到最宽，再定列宽和列左沿。
///
/// 单元格内的行内标记（`**粗**`、`` `码` ``、`~~删~~`）在这里就剥掉，
/// 留下一段段「文字 + 样式」，绘图层只管 shape。放不下时**折行**而不是截断：
/// 行高因此变成「一行一值」（`row_hs`），横线、光标、命中都按 `row_y` 走。
///
/// `col_w` 是用户在界面上拖出来的列宽（会话内，不落盘）：长度与列数一致时
/// 直接取代测量结果，也不再做超宽水位与满宽均分。
fn layout_block_table(
    block: &Block,
    metrics: &Metrics,
    lh: f32,
    col_w: Option<&[f32]>,
) -> ParaLayout {
    // 单元格整格一次成形，不能加中西文间距（会让字形和光标位置错开）
    let metrics = &metrics.without_pangu();
    let pad = 8.0f32;
    let rows = crate::model::tsv_rows(&block.text);
    let cols = crate::model::tsv_cols(&rows).max(1);
    let nrows = rows.len().max(1);
    // 单行行高：表格比正文松一点；多行单元格就是它的整数倍
    let row_h = lh * 1.55;
    // 单元格内每多一行要加多少高（用正文行高，表格本身已经更松了）
    let cell_lh = lh;
    let vpad = (row_h - cell_lh) / 2.0;
    // 已经剥掉标记的单元格（文字 + 样式段）+ 源偏移映射，量宽度和后面折行都用它
    let parsed: Vec<Vec<(String, Vec<CellSpan>, Vec<usize>)>> = (0..nrows)
        .map(|r| {
            (0..cols)
                .map(|c| parse_cell(cell_at_rows(&rows, r, c)))
                .collect()
        })
        .collect();
    let cell_width = |spans: &[CellSpan]| -> f32 {
        let mut sum = 0.0f32;
        let mut pv: Option<char> = None;
        for s in spans {
            for c in s.text.chars() {
                sum += metrics.advance(pv, c, s.style, 1.0);
                pv = Some(c);
            }
        }
        sum
    };
    let mut widths = vec![0.0f32; cols];
    for (c, w) in widths.iter_mut().enumerate() {
        let mut max = 0.0f32;
        for r in 0..nrows {
            if let Some((_, spans, _)) = parsed.get(r).and_then(|row| row.get(c)) {
                max = max.max(cell_width(spans));
            }
        }
        *w = max + 2.0 * pad;
    }
    let total: f32 = widths.iter().sum();
    if let Some(ov) = col_w.filter(|ov| ov.len() == cols) {
        widths.copy_from_slice(ov);
    } else if total > metrics.max_width && total > 0.0 {
        // 超宽时不要等比压：等比会把 3 个字的窄列也压到折行，而宽列还留着大把空白。
        // 改成「水位法」——反复把当前最宽的列压到次宽列的水平，直到总量达标。
        // 这样窄列保持能一行放下，宽列被均匀收紧。
        let floors: Vec<f32> = widths.iter().map(|w| w.clamp(48.0, 120.0)).collect();
        let mut excess = total - metrics.max_width;
        let mut guard = 0;
        while excess > 0.5 && guard < 64 {
            guard += 1;
            // 最宽且还能压的列
            let c1 = (0..cols)
                .filter(|&c| widths[c] > floors[c] + 0.5)
                .max_by(|&a, &b| widths[a].total_cmp(&widths[b]));
            let Some(c1) = c1 else { break };
            // 其余列里最宽的那个（压到它的水平），但不低于自己的下限
            let w2 = (0..cols)
                .filter(|&c| c != c1)
                .map(|c| widths[c])
                .fold(floors[c1], f32::max);
            let target = w2.max(floors[c1]);
            let take = (widths[c1] - target).max(0.5).min(excess);
            widths[c1] -= take;
            excess -= take;
        }
        // 全都压到下限还不够：这时候才允许等比再缩，剩下的少量超出就让它超出去
        if excess > 0.5 {
            let k2 = (metrics.max_width / widths.iter().sum::<f32>()).max(0.6);
            for w in &mut widths {
                *w = (*w * k2).max(48.0);
            }
        }
    } else if total < metrics.max_width {
        // 不满版心时按列均分铺满：表格默认满宽（和 Typora 一致）
        let extra = (metrics.max_width - total) / cols as f32;
        for w in &mut widths {
            *w += extra;
        }
    }
    let mut col_x = Vec::with_capacity(cols);
    let mut acc = 0.0f32;
    for w in &widths {
        col_x.push(acc);
        acc += *w;
    }
    // 列宽定了之后逐格折行
    let mut cells: Vec<Vec<CellLayout>> = Vec::with_capacity(nrows);
    for r in 0..nrows {
        let mut line = Vec::with_capacity(cols);
        for (c, w) in widths.iter().enumerate() {
            let avail = (*w - 2.0 * pad).max(16.0);
            let (_, spans, src_of) = parsed
                .get(r)
                .and_then(|row| row.get(c))
                .cloned()
                .unwrap_or_default();
            let lines = wrap_cell(&spans, avail, metrics);
            let h = (lines.len().max(1) as f32) * cell_lh;
            line.push(CellLayout { lines, h, src_of });
        }
        cells.push(line);
    }
    // 行高：这一行最高的那个格子（单行时就是 row_h）
    let mut row_hs = Vec::with_capacity(nrows);
    let mut row_y = Vec::with_capacity(nrows);
    let mut y = 0.0f32;
    for r in 0..nrows {
        let max_h = cells
            .get(r)
            .map(|row| row.iter().map(|c| c.h).fold(0.0f32, f32::max))
            .unwrap_or(0.0);
        let h = (max_h + 2.0 * vpad).max(row_h);
        row_y.push(y);
        row_hs.push(h);
        y += h;
    }
    ParaLayout {
        lines: Vec::new(),
        height: y + metrics.block_gap,
        width: acc,
        ghost_width: 0.0,
        table: Some(TableLayout {
            col_x,
            col_w: widths,
            pad,
            row_h,
            row_hs,
            row_y,
            cell_lh,
            vpad,
            rows: nrows,
            width: acc,
            cells,
        }),
        header: 0.0,
        math: None,
        diagram: None,
    }
}

/// 取 TSV 里第 r 行第 c 列的原文（表格排版与绘制共用，避免两处各写一遍切分）
fn cell_at_rows(rows: &[Vec<String>], r: usize, c: usize) -> &str {
    rows.get(r)
        .and_then(|row| row.get(c))
        .map(|s| s.as_str())
        .unwrap_or("")
}

/// 单元格原文 → (去掉标记后的纯文本, 样式段, 纯文本字节 → 源字节映射)
fn parse_cell(src: &str) -> (String, Vec<CellSpan>, Vec<usize>) {
    if src.is_empty() {
        return (String::new(), Vec::new(), vec![0]);
    }
    let inl = crate::inline::parse(src);
    let plain = inl.text.clone();
    let mut spans: Vec<CellSpan> = Vec::new();
    let mut at = 0usize;
    for run in &inl.runs {
        let end = (at + run.len).min(plain.len());
        if end <= at || !plain.is_char_boundary(at) || !plain.is_char_boundary(end) {
            at = end;
            continue;
        }
        let text = plain[at..end].to_string();
        match spans.last_mut() {
            Some(last) if last.style == run.style => last.text.push_str(&text),
            _ => spans.push(CellSpan {
                text,
                style: run.style,
            }),
        }
        at = end;
    }
    if spans.is_empty() {
        spans.push(CellSpan {
            text: plain.clone(),
            style: Style::PLAIN,
        });
    }
    let src_of = plain_to_src_map(src, &plain);
    (plain, spans, src_of)
}

/// 纯文本字节位置 → 源字节位置。
///
/// 只做一件事：沿着两个串走，源串里对不上的字符（`**`、``` ` ```、`](url)`）跳过。
/// 比在 `inline::parse` 里记映射省事得多——解析器一行都不用改。
fn plain_to_src_map(src: &str, plain: &str) -> Vec<usize> {
    let mut map = Vec::with_capacity(plain.len() + 1);
    let mut si = 0usize;
    let mut pi = 0usize;
    while pi < plain.len() {
        let pc = match plain[pi..].chars().next() {
            Some(c) => c,
            None => break,
        };
        // 从 si 起找这个字符
        let mut found: Option<usize> = None;
        for (off, sc) in src[si..].char_indices() {
            if sc == pc {
                found = Some(si + off);
                break;
            }
        }
        match found {
            Some(j) => {
                for k in 0..pc.len_utf8() {
                    map.push(j + k);
                }
                si = j + pc.len_utf8();
                pi += pc.len_utf8();
            }
            None => {
                // 对不上（转义、异常标记）：剩下的整段按恒等处理，至少不 panic
                while map.len() < plain.len() {
                    map.push(si.min(src.len()));
                }
                break;
            }
        }
    }
    while map.len() <= plain.len() {
        map.push(if pi >= plain.len() { src.len() } else { si });
    }
    map
}

/// 把一段段带样式的文字折进 `avail` 宽度
fn wrap_cell(spans: &[CellSpan], avail: f32, metrics: &Metrics) -> Vec<CellLine> {
    let mut lines: Vec<CellLine> = Vec::new();
    let mut cur = CellLine::default();
    let mut cur_w = 0.0f32;
    // 已经排进 `cur` 的纯文本字节数：下一行从这开始
    let mut plain_at = 0usize;
    let mut pv: Option<char> = None;
    for span in spans {
        for ch in span.text.chars() {
            let w = metrics.advance(pv, ch, span.style, 1.0);
            pv = Some(ch);
            // 行首再宽也放（否则宽字符会死循环），非行首超了才换行
            if cur_w + w > avail && cur_w > 0.0 {
                cur.w = cur_w;
                lines.push(std::mem::take(&mut cur));
                cur.start = plain_at;
                cur_w = 0.0;
            }
            match cur.spans.last_mut() {
                Some(last) if last.style == span.style => last.text.push(ch),
                _ => cur.spans.push(CellSpan {
                    text: ch.to_string(),
                    style: span.style,
                }),
            }
            cur_w += w;
            plain_at += ch.len_utf8();
        }
    }
    if cur_w > 0.0 || lines.is_empty() {
        cur.w = cur_w;
        lines.push(cur);
    }
    lines
}

pub fn layout_block(block: &Block, metrics: &Metrics, ghost: &[(usize, String)]) -> ParaLayout {
    layout_block_ex(block, metrics, ghost, true)
}

/// 同上，但可以关掉公式渲染：光标落在公式块里时按源码排版（和 Typora 一样），
/// 否则一个字都改不了——公式画出来就没有字符可点了。
pub fn layout_block_ex(
    block: &Block,
    metrics: &Metrics,
    ghost: &[(usize, String)],
    render_math: bool,
) -> ParaLayout {
    layout_block_cols(block, metrics, ghost, render_math, None)
}

/// 再带一层「用户拖出来的列宽」（只对表格块有意义，长度与列数不一致就忽略）。
pub fn layout_block_cols(
    block: &Block,
    metrics: &Metrics,
    ghost: &[(usize, String)],
    render_math: bool,
    col_w: Option<&[f32]>,
) -> ParaLayout {
    let scale = Metrics::scale_for(block.kind);
    let lh = metrics.line_height() * scale;
    // 嵌套缩进：列表项、被列表包着的段落整体右移，可排宽度同步收窄。
    // 代码块和标题不缩进——代码缩进会破坏可读性，标题缩进看起来像正文续行。
    let nest = if matches!(block.kind, BlockKind::Heading(_)) {
        // 标题左侧留出自动编号的位置，正文与光标一起右移
        metrics.heading_gutter
    } else if matches!(
        block.kind,
        BlockKind::Bullet | BlockKind::Ordered(_) | BlockKind::Task(_) | BlockKind::Paragraph
    ) {
        block.indent as f32 * NEST_STEP
    } else if block.kind == BlockKind::Quote {
        // 引用也按层右移：`> > x` 比 `> x` 再缩进一级，和竖线条数对得上
        block.indent as f32 * NEST_STEP
    } else {
        0.0
    };
    let width_limit = (metrics.max_width - nest).max(metrics.max_width * 0.25);
    let is_code = matches!(block.kind, BlockKind::CodeFence(_));
    // 代码块头部：一行高的条带，放语言标签和折叠按钮。
    // 它必须计入块高，否则绘制时会挤在第一行代码上。
    let header = if is_code && !metrics.bare_code {
        lh
    } else {
        0.0
    };
    let char_style = if is_code {
        Style {
            code: true,
            ..Style::PLAIN
        }
    } else {
        Style::PLAIN
    };
    // 续行缩进：代码块不缩进（缩进会破坏代码的可读性）；标题也不缩进——
    // 标题折行本来就短，缩进去反而像正文的续行，和 Typora 的观感不一致。
    // 有编号栏时标题的续行要跟着对齐到正文起点。
    let cont = if is_code {
        0.0
    } else if matches!(block.kind, BlockKind::Heading(_)) {
        nest
    } else {
        metrics.continuation_indent * scale + nest
    };

    // ```mermaid 的代码块：认得出就画成图，认不出（别的图种、写坏了）
    // 就原样当代码块显示，绝不吞内容
    if is_code
        && render_math
        && block
            .fence_info
            .as_deref()
            .map(|s| s.eq_ignore_ascii_case("mermaid"))
            .unwrap_or(false)
    {
        if let Some(d) = crate::mermaid::layout(&block.text, metrics, metrics.font_size * 0.85) {
            let pad = metrics.block_gap;
            // 图块不画代码块头部条（语言标签/折叠）——它已经不是代码了，
            // 留一条「mermaid · N 行」压在图上只会让人以为没渲染成功
            return ParaLayout {
                lines: Vec::new(),
                height: d.h + pad * 2.0,
                width: d.w,
                ghost_width: 0.0,
                table: None,
                header: 0.0,
                math: None,
                diagram: Some(d),
            };
        }
    }

    // 把幽灵标记折算成「某个字节位置之前要多占的宽度」，避免真的拼接字符串
    let mut ghost_at: Vec<(usize, f32)> = ghost
        .iter()
        .map(|(pos, s)| {
            let w: f32 = {
                let mut sum = 0.0f32;
                let mut pv: Option<char> = None;
                for c in s.chars() {
                    sum += metrics.advance(pv, c, char_style, scale);
                    pv = Some(c);
                }
                sum
            };
            (*pos, w)
        })
        .collect();
    ghost_at.sort_by_key(|g| g.0);
    let ghost_width: f32 = ghost_at.iter().map(|(_, w)| w).sum();

    let mut lines: Vec<Line> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut line_from = 0usize;
    let mut text_from = 0usize;
    let mut text_x = nest;
    let mut x = nest;
    let mut line_h = lh;
    let mut ghost_i = 0usize;
    let mut max_line_w = 0.0f32;

    // 收掉当前文本片段
    fn close_text(pieces: &mut Vec<Piece>, from: usize, to: usize, x: f32) {
        if to > from {
            pieces.push(Piece::Text {
                start: from,
                end: to,
                x,
            });
        }
    }

    if block.kind == BlockKind::Table {
        return layout_block_table(block, metrics, lh, col_w);
    }

    if block.kind == BlockKind::Math && render_math {
        // 行间公式：解析 + 排版都在核心做，视图层只负责把字形和横线画出去。
        // 一个用不上的 LaTeX 子集也不该拖累「打开文档」——解析是线性的、没有依赖。
        let expr = crate::math::parse(&block.text);
        let m = crate::math::layout(&expr, metrics, metrics.font_size * 1.15);
        let pad = metrics.block_gap;
        return ParaLayout {
            lines: Vec::new(),
            height: m.asc + m.desc + pad * 2.0,
            width: m.w,
            ghost_width: 0.0,
            table: None,
            header: 0.0,
            math: Some(m),
            diagram: None,
        };
    }

    if matches!(block.kind, BlockKind::LinkDef) {
        // 链接定义行：留在文档里才能原样写回，但用户看不见它（和 Typora 一样）
        return ParaLayout {
            lines: Vec::new(),
            height: 0.0,
            width: 0.0,
            ghost_width: 0.0,
            table: None,
            header: 0.0,
            math: None,
            diagram: None,
        };
    }

    if matches!(block.kind, BlockKind::Image) {
        // 块级图片：不产生任何文本行，整块高度就是图片显示高度 + 块间距
        // 尺寸未知（还没解码出来）时按「满版心 + 2:1」占位，
        // 不能按 1×1 算，否则图片加载完之前整块会塌成一条线
        let (iw, ih) = block
            .image
            .unwrap_or((metrics.max_width, metrics.max_width * 0.5));
        let iw = iw.max(1.0);
        let ih = ih.max(1.0);
        let disp_w = metrics.max_width.min(iw);
        let disp_h = disp_w * (ih / iw);
        return ParaLayout {
            lines: Vec::new(),
            height: disp_h + metrics.block_gap,
            width: disp_w,
            ghost_width: 0.0,
            table: None,
            header: 0.0,
            math: None,
            diagram: None,
        };
    }

    if block.text.is_empty() {
        // 空段落也要占一行
        lines.push(Line {
            start: 0,
            end: 0,
            width: 0.0,
            h: lh,
            pieces: Vec::new(),
        });
        return ParaLayout {
            lines,
            // 代码块空着也要留出头部（语言标签那条），否则光标一进就跳
            height: header + (lh * 0.45).max(metrics.block_gap),
            width: ghost_width,
            ghost_width,
            table: None,
            header,
            math: None,
            diagram: None,
        };
    }

    let bytes = block.text.as_bytes();
    let mut i = 0usize;
    // 同一行里紧挨着的上一个字：中西文自动间距（盘古之白）靠它判断要不要留空隙
    let mut prev_c: Option<char> = None;
    while i < bytes.len() {
        // 该位置的幽灵标记宽度先计入
        while ghost_i < ghost_at.len() && ghost_at[ghost_i].0 <= i {
            x += ghost_at[ghost_i].1;
            ghost_i += 1;
        }

        let rest = &block.text[i..];
        let c = rest.chars().next().unwrap();
        let style = if is_code {
            char_style
        } else {
            block.style_at(i)
        };

        // 硬换行：代码块与手写换行都走这里
        if c == '\n' {
            close_text(&mut pieces, text_from, i, text_x);
            lines.push(Line {
                start: line_from,
                end: i,
                width: x,
                h: line_h,
                pieces: std::mem::take(&mut pieces),
            });
            max_line_w = max_line_w.max(x);
            x = cont;
            line_from = i + 1;
            text_from = i + 1;
            text_x = cont;
            line_h = lh;
            prev_c = None;
            i += 1;
            continue;
        }

        // 行内公式（同样是 U+FFFC，来源记在 inline_math 里）：按公式自身的宽度占位，
        // 盒子高 = asc + desc，行高跟着涨，但基线仍然落在这一行的文字基线上（近似居中）
        if c == crate::model::OBJ_CHAR && !block.inline_math.is_empty() {
            if let Some((_, src)) = block.inline_math.iter().find(|(p, _)| *p == i) {
                let expr = crate::math::parse(src);
                let mb = crate::math::layout(&expr, metrics, metrics.font_size);
                let inline_natural = mb.w.max(1.0);
                let math_h = (mb.asc + mb.desc).max(lh * 0.6);
                // 一行放不下就先断到下一行（公式本身不再内部折行）
                if x + inline_natural > width_limit && i > line_from {
                    close_text(&mut pieces, text_from, i, text_x);
                    lines.push(Line {
                        start: line_from,
                        end: i,
                        width: x,
                        h: line_h,
                        pieces: std::mem::take(&mut pieces),
                    });
                    max_line_w = max_line_w.max(x);
                    x = cont;
                    text_from = i;
                    text_x = cont;
                    line_h = lh;
                }
                close_text(&mut pieces, text_from, i, text_x);
                let piece_h = math_h.min(lh * 2.4);
                pieces.push(Piece::Image {
                    pos: i,
                    x,
                    w: inline_natural,
                    h: piece_h,
                });
                x += inline_natural + OBJ_HGAP;
                max_line_w = max_line_w.max(x);
                line_h = line_h.max(piece_h);
                i += c.len_utf8();
                line_from = i;
                text_from = i;
                text_x = x;
                prev_c = None;
                continue;
            }
        }

        // 行内图片（文本里的 U+FFFC）
        if c == crate::model::OBJ_CHAR {
            if let Some(img) = block.images.iter().find(|im| im.pos == i) {
                let (iw, ih) = img.size.unwrap_or((width_limit, width_limit * 0.5));
                let iw = iw.max(1.0);
                let ih = ih.max(1.0);
                let disp_w = width_limit.min(iw);
                let disp_h = disp_w * (ih / iw);
                // 小图且这一行还放得下 → 跟文字同一条 baseline 混排；
                // 放不下或者太高 → 退化成独占一行（浏览器的行为也是这样）
                let inline = x + disp_w <= width_limit && disp_h <= lh * 1.6;
                if inline {
                    close_text(&mut pieces, text_from, i, text_x);
                    pieces.push(Piece::Image {
                        pos: i,
                        x,
                        w: disp_w,
                        h: disp_h,
                    });
                    x += disp_w + OBJ_HGAP;
                    max_line_w = max_line_w.max(x);
                    line_h = line_h.max(disp_h);
                } else {
                    close_text(&mut pieces, text_from, i, text_x);
                    if !pieces.is_empty() {
                        lines.push(Line {
                            start: line_from,
                            end: i,
                            width: x,
                            h: line_h,
                            pieces: std::mem::take(&mut pieces),
                        });
                        max_line_w = max_line_w.max(x);
                    }
                    lines.push(Line {
                        start: i,
                        end: i + c.len_utf8(),
                        width: disp_w,
                        h: disp_h + OBJ_VGAP,
                        pieces: vec![Piece::Image {
                            pos: i,
                            x: 0.0,
                            w: disp_w,
                            h: disp_h,
                        }],
                    });
                    max_line_w = max_line_w.max(disp_w);
                    x = 0.0;
                    line_h = lh;
                }
                i += c.len_utf8();
                line_from = i;
                text_from = i;
                text_x = x;
                prev_c = None;
                continue;
            }
        }

        let gap = metrics.gap(prev_c, c, style) * scale;
        // 挤压和空隙都靠「断开文本片段」落到实处：片段在自己的 x 处起画。
        // 空隙断在**后一个字之前**；挤压要断在**标点之后**，所以看的是 prev。
        let squeeze_prev = prev_c
            .map(|p| metrics.squeeze(p, style) < 0.0)
            .unwrap_or(false);
        let w = metrics.advance(prev_c, c, style, scale);
        let next = i + c.len_utf8();
        if (gap > 0.0 || squeeze_prev) && text_from < i {
            // 空隙/挤压靠「断开文本片段」落到实处：各片段在自己的 x 处起画，
            // 片段的 x 已经把空隙与挤压算进去了，画出来就是真的空白/真的收紧。
            close_text(&mut pieces, text_from, i, text_x);
            text_from = i;
            text_x = x;
        }

        // 行内代码/链接等不可断，这里只做保守处理：超限时才断
        let overflow = x + w > width_limit && i > line_from;
        if overflow && !(is_code && no_line_start(c)) {
            // 避头尾：当前字符不能落在行首时，硬着头皮跟着上一行
            if no_line_start(c) && !is_code {
                if text_from == i {
                    text_x = x;
                }
                x += w;
                i = next;
                max_line_w = max_line_w.max(x);
                prev_c = Some(c);
                continue;
            }
            // 断点选择：中文可以在任意字之间断，只有断在拉丁单词中间时才回退到上一个空格。
            // 这条很关键——否则一段中文里只要出现一个英文单词，整行都会退到那个空格处，
            // 屏幕上看就是"每段第一行短一大截"。
            let width_of = |a: usize, b: usize| -> f32 {
                let Some(s) = block.text.get(a..b) else {
                    return 0.0;
                };
                let mut pv = block.text[..a].chars().next_back();
                let mut sum = 0.0f32;
                for (k, ch) in s.char_indices() {
                    let st = if is_code {
                        char_style
                    } else {
                        block.style_at(a + k)
                    };
                    sum += metrics.advance(pv, ch, st, scale);
                    pv = Some(ch);
                }
                sum
            };
            let prev = block.text[..i].chars().next_back();
            let in_latin_word =
                matches!(prev, Some(p) if p.is_ascii_alphanumeric()) && c.is_ascii_alphanumeric();
            let seg = &block.text[line_from..i];
            let brk = if in_latin_word {
                seg.rfind(' ').map(|p| line_from + p + 1).unwrap_or(i)
            } else {
                i
            };
            let brk = if brk <= line_from { i } else { brk };
            // 避尾：开括号/开引号别留在行尾，跟后面的内容一起落到下一行
            // （代码块是原样展示，不参与中文排版规则）
            let brk = if is_code {
                brk
            } else {
                pull_off_line_end(&block.text, line_from, brk)
            };
            // 整行都放不下一个字符：不换行，硬撑，保证有进展
            if brk == line_from {
                if text_from == i {
                    text_x = x;
                }
                x += w;
                i = next;
                max_line_w = max_line_w.max(x);
                prev_c = Some(c);
                continue;
            }
            // 断点可能回退到更早的位置：行宽按实际断点重算，回退掉的尾巴算进下一行的起点
            let w_line = width_of(line_from, brk);
            close_text(&mut pieces, text_from, brk, text_x);
            lines.push(Line {
                start: line_from,
                end: brk,
                width: w_line,
                h: line_h,
                pieces: std::mem::take(&mut pieces),
            });
            max_line_w = max_line_w.max(w_line);
            x = cont + width_of(brk, i);
            max_line_w = max_line_w.max(x);
            line_from = brk;
            text_from = brk;
            text_x = cont;
            line_h = lh;
            prev_c = Some(c);
            continue;
        }

        if text_from == i {
            text_x = x;
        }
        x += w;
        max_line_w = max_line_w.max(x);
        prev_c = Some(c);
        i = next;
    }

    if text_from < bytes.len() {
        close_text(&mut pieces, text_from, bytes.len(), text_x);
    }
    if !pieces.is_empty() || lines.is_empty() {
        lines.push(Line {
            start: line_from,
            end: bytes.len(),
            width: x,
            h: line_h,
            pieces,
        });
        max_line_w = max_line_w.max(x);
    }

    let total_h: f32 = lines.iter().map(|l| l.h).sum();
    ParaLayout {
        lines,
        height: header + total_h + metrics.block_gap,
        width: max_line_w,
        ghost_width,
        table: None,
        header,
        math: None,
        diagram: None,
    }
}

/// 折叠起来的代码块：只有头部（语言 + `N 行`），没有文本行。
///
/// 折叠**不改模型**——文本、偏移量、序列化全都不动，只是排版不给它行。
/// 所以「折叠 → 展开」是零成本的，也不会影响写回文件。
fn layout_block_folded(block: &Block, metrics: &Metrics) -> ParaLayout {
    let lh = metrics.line_height() * Metrics::scale_for(block.kind);
    ParaLayout {
        lines: Vec::new(),
        height: lh + metrics.block_gap,
        width: 0.0,
        ghost_width: 0.0,
        table: None,
        header: lh,
        math: None,
        diagram: None,
    }
}

/// Fenwick 树：前缀和 + 前缀二分。
#[derive(Clone, Debug, Default)]
pub struct Fenwick {
    n: usize,
    tree: Vec<f64>,
}

impl Fenwick {
    pub fn new(n: usize) -> Self {
        Fenwick {
            n,
            tree: vec![0.0; n + 1],
        }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    pub fn reset(&mut self, n: usize) {
        self.n = n;
        self.tree.clear();
        self.tree.resize(n + 1, 0.0);
    }

    #[allow(clippy::manual_isolate_lowest_one)] // 手写 `i & -i` 比新 API 更直观，且这里就是教导级代码
    pub fn add(&mut self, idx: usize, delta: f64) {
        let mut i = idx + 1;
        while i <= self.n {
            self.tree[i] += delta;
            i += i & i.wrapping_neg();
        }
    }

    /// `[0, idx)` 的和
    #[allow(clippy::manual_isolate_lowest_one)]
    pub fn prefix(&self, idx: usize) -> f64 {
        let mut i = idx.min(self.n);
        let mut s = 0.0;
        while i > 0 {
            s += self.tree[i];
            i -= i & i.wrapping_neg();
        }
        s
    }

    pub fn total(&self) -> f64 {
        self.prefix(self.n)
    }

    /// 第一个满足 `prefix(i+1) > y` 的下标
    pub fn lower_bound(&self, y: f64) -> usize {
        let mut pos = 0usize;
        let mut acc = 0.0f64;
        let mut step = 1usize;
        while step * 2 <= self.n {
            step *= 2;
        }
        let mut k = step;
        while k > 0 {
            if pos + k <= self.n && acc + self.tree[pos + k] <= y {
                pos += k;
                acc += self.tree[pos];
            }
            k >>= 1;
        }
        pos.min(self.n.saturating_sub(1))
    }
}

/// 段落级布局缓存。
pub struct LayoutCache {
    metrics: Metrics,
    heights: Vec<f64>,
    fenwick: Fenwick,
    cache: Vec<Option<Arc<ParaLayout>>>,
    /// 折叠起来的块（按 `Block.id`，不是下标——编辑会让下标漂，id 不会）
    folded: std::collections::HashSet<u64>,
    /// 被所属标题折叠藏起来的块（同上，按 `Block.id`）：不排版、高度 0、不绘制
    hidden: std::collections::HashSet<u64>,
    /// 用户在界面上拖出来的表格列宽（按 `Block.id`，同样不跟下标走）。
    /// 只在会话内有效：不写 `.md`，也不写任何 sidecar。
    col_w: std::collections::HashMap<u64, Vec<f32>>,
    /// 统计：累计真正做过几次段落排版（用来证明缓存生效）
    pub layout_ops: u64,
    /// 排队等着精确排版的块（打开大文档时只排首屏，改宽度/字号后整篇重排）。
    /// 用「队列 + 游标」而不是 `remove(0)`：四万多块时搬数组比排版还慢。
    pending: Vec<usize>,
    pending_pos: usize,
    /// 整篇缓存已过期（宽度/字号变了）。**故意不立刻清空 `cache`**：
    /// 四万多个 `Arc<ParaLayout>` 一次性 drop 要 10 ms，拖窗口每帧都付这笔钱就卡了。
    /// 过期期间读缓存一律当没有，重排时把旧值就地换掉，析构成本摊到每块上。
    stale: bool,
}

impl LayoutCache {
    pub fn new(metrics: Metrics) -> Self {
        LayoutCache {
            metrics,
            heights: Vec::new(),
            fenwick: Fenwick::default(),
            cache: Vec::new(),
            folded: std::collections::HashSet::new(),
            hidden: std::collections::HashSet::new(),
            col_w: std::collections::HashMap::new(),
            layout_ops: 0,
            pending: Vec::new(),
            pending_pos: 0,
            stale: false,
        }
    }

    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// 整份替换排版参数（换字号、换度量、切源码模式时用），并作废全部排版缓存。
    pub fn set_metrics(&mut self, metrics: Metrics) {
        self.metrics = metrics;
        self.invalidate_all(self.cache.len());
    }

    /// 窗口尺寸变化后重设排版宽度：只改 max_width 时可保留字符度量，
    /// 但断行结果全变，所以必须清空缓存并整体重建高度表。
    ///
    /// 这里**不再同步排完**：四万多块全排一次 10 ms 上下，拖窗口时每一帧都要付这笔钱。
    /// 改成「清缓存 + 全篇入队」，高度表暂时沿用旧值（滚动条先不动），
    /// 之后由 `warm` 按帧预算补齐、`visible` 遇到可见块顺手精确——见 `warm`。
    pub fn set_max_width(&mut self, max_width: f32, blocks: &[Block]) {
        if (self.metrics.max_width - max_width).abs() < 0.5 {
            return;
        }
        self.metrics.max_width = max_width;
        self.invalidate_all(blocks.len());
    }

    /// 字号变化后重设排版参数：字宽（`measure`）本身按比例缩放，所以不用重新测量，
    /// 但每块的行高、断行位置全变了，必须清空缓存；同样交给 `warm` 分批重建。
    pub fn set_font_size(&mut self, font_size: f32, blocks: &[Block]) {
        if (self.metrics.font_size - font_size).abs() < 0.05 {
            return;
        }
        self.metrics.font_size = font_size;
        self.invalidate_all(blocks.len());
    }

    /// 行距变化后重设排版参数：同样只改参数 + 清缓存，交给 `warm` 分批重建。
    pub fn set_line_ratio(&mut self, ratio: f32, blocks: &[Block]) {
        if (self.metrics.line_ratio - ratio).abs() < 0.01 {
            return;
        }
        self.metrics.line_ratio = ratio;
        self.invalidate_all(blocks.len());
    }

    /// 把所有块标成「待精确排」：高度沿用旧值，缓存整体作废（不清内存，见 `stale`）。
    pub fn invalidate_all(&mut self, n: usize) {
        let n = n.min(self.cache.len());
        self.stale = true;
        self.pending.clear();
        self.pending.extend(0..n);
        self.pending_pos = 0;
    }

    /// 还有多少块没精确排过（0 表示已经全量对齐）。
    pub fn pending_count(&self) -> usize {
        self.pending.len().saturating_sub(self.pending_pos)
    }

    /// 把队首的块排到累计高度超过 `until_y` 为止（打开大文档时「只排首屏」）。
    /// 返回是否已排完。
    pub fn warm_until(&mut self, blocks: &[Block], until_y: f64) -> bool {
        while self.pending_pos < self.pending.len() {
            if self.y_of(self.pending[self.pending_pos]) >= until_y {
                return false;
            }
            self.warm_step(blocks);
        }
        self.settle();
        true
    }

    /// 按时间预算继续排一批，返回是否还有剩下的。
    ///
    /// 调用方（视图层）在每帧末尾给个 1 ms 左右的预算，几帧就能把一篇
    /// 百万字文档补齐；期间窗口照常响应输入，不会再出现「打开要等一下」。
    pub fn warm(&mut self, blocks: &[Block], budget_us: u64) -> bool {
        let t0 = std::time::Instant::now();
        while self.pending_pos < self.pending.len() {
            self.warm_step(blocks);
            if t0.elapsed().as_micros() as u64 >= budget_us {
                break;
            }
        }
        self.settle();
        self.pending_pos < self.pending.len()
    }

    /// 一路排到第 `idx` 块（含）为止，返回那一块是否已经精确排过。
    /// 队列天生是从 0 递增的，所以「过了目标就当排完」，不会把后面的块白排。
    pub fn warm_to_index(&mut self, blocks: &[Block], idx: usize) -> bool {
        while self.pending_pos < self.pending.len() {
            if self.pending[self.pending_pos] > idx {
                break;
            }
            self.warm_step(blocks);
        }
        self.settle();
        matches!(self.cache.get(idx), Some(Some(_)))
    }

    /// 排队首那一块（已经排过就只记账）。
    fn warm_step(&mut self, blocks: &[Block]) {
        let idx = self.pending[self.pending_pos];
        self.pending_pos += 1;
        let Some(b) = blocks.get(idx) else {
            return;
        };
        if !self.stale && matches!(self.cache.get(idx), Some(Some(_))) {
            return;
        }
        self.relayout(idx, b);
    }

    /// 队列排空即「全篇已按当前 metrics 排过」，过期标记可以撤了。
    fn settle(&mut self) {
        if self.pending_pos >= self.pending.len() {
            self.stale = false;
        }
    }

    /// 丢掉排队状态（队列是「按当前 metrics 重排」的清单，结构一变就得重建）。
    fn clear_pending(&mut self) {
        self.pending.clear();
        self.pending_pos = 0;
    }

    pub fn is_folded(&self, id: u64) -> bool {
        self.folded.contains(&id)
    }

    /// 折叠/展开一块（就地改那一块的高度，不碰别的块）。
    pub fn toggle_fold(&mut self, idx: usize, blocks: &[Block]) -> bool {
        let Some(b) = blocks.get(idx) else {
            return false;
        };
        let id = b.id;
        let on = !self.folded.contains(&id);
        if on {
            self.folded.insert(id);
        } else {
            self.folded.remove(&id);
        }
        for (i, blk) in blocks.iter().enumerate() {
            if i >= self.heights.len() {
                break;
            }
            if blk.id == id {
                self.invalidate(i);
                self.relayout(i, blk);
            }
        }
        on
    }

    /// 展开一块（光标走进去时必须展开，否则字打进看不见的地方）。
    pub fn unfold(&mut self, idx: usize, blocks: &[Block]) -> bool {
        let Some(b) = blocks.get(idx) else {
            return false;
        };
        if self.folded.remove(&b.id) {
            self.invalidate(idx);
            self.relayout(idx, b);
            true
        } else {
            false
        }
    }

    /// 与文档块数对齐。新增的块视为脏。
    pub fn sync_len(&mut self, n: usize) {
        if self.heights.len() == n {
            return;
        }
        self.heights.resize(n, 0.0);
        self.cache.resize_with(n, || None);
        // 排队表存的是下标，块数一变就全错位。还有没排完的块时干脆按新块数重排一遍
        // （已排过的 `warm_step` 会跳过，不会白算）；排完的空队列直接丢弃，零成本。
        if self.pending_count() > 0 {
            self.pending = (0..n).collect();
            self.pending_pos = 0;
        } else {
            self.clear_pending();
        }
        // 结构变化后整体重建前缀树（O(n)，只发生在增删块时）
        self.fenwick.reset(n);
        let mut fenwick = Fenwick::new(n);
        for (i, h) in self.heights.iter().enumerate() {
            fenwick.add(i, *h);
        }
        self.fenwick = fenwick;
    }

    /// 算一块的排版（折叠的代码块只算头部；被节折叠藏起来的块高度为 0）
    fn build(&self, block: &Block, ghost: &[(usize, String)]) -> ParaLayout {
        if ghost.is_empty() && self.hidden.contains(&block.id) {
            ParaLayout {
                lines: Vec::new(),
                height: 0.0,
                width: 0.0,
                ghost_width: 0.0,
                table: None,
                header: 0.0,
                math: None,
                diagram: None,
            }
        } else if ghost.is_empty() && self.folded.contains(&block.id) {
            layout_block_folded(block, &self.metrics)
        } else {
            layout_block_cols(
                block,
                &self.metrics,
                ghost,
                true,
                self.col_w.get(&block.id).map(|v| v.as_slice()),
            )
        }
    }

    /// 节折叠：把一批块从版面上藏起来（高度归 0）。返回是否真的变了。
    pub fn set_hidden(&mut self, ids: std::collections::HashSet<u64>, blocks: &[Block]) -> bool {
        if self.hidden == ids {
            return false;
        }
        self.hidden = ids;
        for (i, b) in blocks.iter().enumerate() {
            let should_hide = self.hidden.contains(&b.id);
            let is_zero = self.heights.get(i).copied().unwrap_or(-1.0) == 0.0;
            if should_hide != is_zero {
                self.invalidate(i);
                self.relayout(i, b);
            }
        }
        true
    }

    pub fn is_hidden(&self, id: u64) -> bool {
        self.hidden.contains(&id)
    }

    /// 记下用户拖出来的列宽并立刻重排这一块（别的块不动）。
    /// 返回 `false` 表示这块不是表格或者当前没排版过（那就等它自己排）。
    pub fn set_col_widths(&mut self, idx: usize, widths: Vec<f32>, blocks: &[Block]) -> bool {
        let Some(block) = blocks.get(idx) else {
            return false;
        };
        if block.kind != BlockKind::Table {
            return false;
        }
        self.col_w.insert(block.id, widths);
        self.relayout(idx, block);
        true
    }

    /// 丢掉这块的列宽覆盖，回到按内容测量（双击列边界走这里）。
    pub fn clear_col_widths(&mut self, idx: usize, blocks: &[Block]) -> bool {
        let Some(block) = blocks.get(idx) else {
            return false;
        };
        if self.col_w.remove(&block.id).is_none() {
            return false;
        }
        self.relayout(idx, block);
        true
    }

    /// 这块有没有被手动改过列宽。
    pub fn has_col_widths(&self, block: &Block) -> bool {
        self.col_w.contains_key(&block.id)
    }

    /// 手动列宽（没有就是 `None`）；绘制层在缓存之外自己排一块时也要带上它。
    pub fn col_widths(&self, block: &Block) -> Option<&[f32]> {
        self.col_w.get(&block.id).map(|v| v.as_slice())
    }

    /// 取排版结果；没有就打一次。
    pub fn get(&mut self, idx: usize, block: &Block) -> Arc<ParaLayout> {
        self.sync_len_at_least(idx + 1);
        if !self.stale {
            if let Some(Some(l)) = self.cache.get(idx) {
                return l.clone();
            }
        }
        let l = Arc::new(self.build(block, &[]));
        self.layout_ops += 1;
        if idx < self.heights.len() {
            self.heights[idx] = l.height as f64;
            self.fenwick.add(idx, 0.0); // 占位，真正的 delta 由 set_height 负责
        }
        self.cache[idx] = Some(l.clone());
        l
    }

    fn sync_len_at_least(&mut self, n: usize) {
        if self.heights.len() < n {
            self.sync_len(n);
        }
    }

    /// 写入某块的新高度（编辑后调用）。
    pub fn set_height(&mut self, idx: usize, _block: &Block, layout: ParaLayout) {
        self.sync_len_at_least(idx + 1);
        let old = self.heights[idx];
        let new = layout.height as f64;
        if (new - old).abs() > f64::EPSILON {
            self.heights[idx] = new;
            self.fenwick.add(idx, new - old);
        }
        self.cache[idx] = Some(Arc::new(layout));
    }

    /// 重排某块并刷新高度。
    pub fn relayout(&mut self, idx: usize, block: &Block) -> Arc<ParaLayout> {
        let l = Arc::new(self.build(block, &[]));
        self.layout_ops += 1;
        self.set_height(idx, block, (*l).clone());
        l
    }

    pub fn cache_peek(&self, idx: usize) -> Option<&Arc<ParaLayout>> {
        if self.stale {
            return None;
        }
        self.cache.get(idx).and_then(|c| c.as_ref())
    }

    pub fn invalidate(&mut self, idx: usize) {
        if idx < self.cache.len() {
            self.cache[idx] = None;
        }
    }

    pub fn y_of(&self, idx: usize) -> f64 {
        self.fenwick.prefix(idx.min(self.heights.len()))
    }

    pub fn total_height(&self) -> f64 {
        self.fenwick.total()
    }

    pub fn block_at(&self, y: f64) -> usize {
        if self.heights.is_empty() {
            return 0;
        }
        self.fenwick.lower_bound(y.max(0.0))
    }

    pub fn height_of(&self, idx: usize) -> f64 {
        self.heights.get(idx).copied().unwrap_or(0.0)
    }

    /// 某块的头部高度（代码块的语言条）；没排过就是 0
    pub fn header_of(&self, idx: usize) -> f32 {
        self.cache
            .get(idx)
            .and_then(|c| c.as_ref())
            .map(|l| l.header)
            .unwrap_or(0.0)
    }

    /// 视口内可见的块（按需排版，不遍历全文）。
    pub fn visible(&mut self, blocks: &[Block], scroll: f64, viewport: f64) -> Vec<(usize, f64)> {
        let mut out = Vec::new();
        if blocks.is_empty() {
            return out;
        }
        let mut idx = if self.total_height() <= 0.0 {
            0
        } else {
            self.block_at(scroll)
        };
        // 视口上方的块首行也要画（部分可见）
        let mut y = self.y_of(idx);
        while idx < blocks.len() && y < scroll + viewport {
            if self.hidden.contains(&blocks[idx].id) {
                idx += 1;
                y = self.y_of(idx);
                continue;
            }
            if self.stale || self.cache.get(idx).map(|c| c.is_none()).unwrap_or(true) {
                self.relayout(idx, &blocks[idx]);
            }
            // 重排可能改变高度，重新取一次 y
            y = self.y_of(idx);
            out.push((idx, y));
            idx += 1;
            y = self.y_of(idx);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BlockKind;

    #[test]
    fn table_cells_never_get_pangu_gap() {
        // 单元格是整格一次成形再画的：这里必须和「按字宽直接相加」严格一致，
        // 否则点击定位会落在字缝里。
        let m = Metrics {
            max_width: 900.0,
            ..Metrics::default()
        };
        let block = Block::new(1, BlockKind::Table, "中文English\t第二列\n甲乙123\t丙");
        let l = layout_block(&block, &m, &[]);
        let t = l.table.expect("要有表格排版");
        let cell = t.cell(0, 0).expect("第一格");
        let want: f32 = cell.lines[0]
            .spans
            .iter()
            .flat_map(|s| s.text.chars().map(move |c| (c, s.style)))
            .map(|(c, st)| m.char_width(c, st, 1.0))
            .sum();
        assert!(
            (cell.lines[0].w - want).abs() < 0.01,
            "单元格宽 {} != 纯字宽 {want}",
            cell.lines[0].w
        );
        // 同样的字在正文里是要多出两个空隙的
        let p = Block::new(2, BlockKind::Paragraph, "中文English");
        let pl = layout_block(&p, &m, &[]);
        assert!(
            pl.lines[0].width - want > m.font_size * PANGU_GAP,
            "正文里应当比纯字宽更宽"
        );
    }

    #[test]
    fn pangu_gap_only_between_cjk_and_latin() {
        let m = Metrics {
            max_width: 900.0,
            ..Metrics::default()
        };
        let p = Style::PLAIN;
        let w = |a: char, b: char| m.advance(Some(a), b, p, 1.0) - m.char_width(b, p, 1.0);
        // 汉字 ↔ 拉丁字母/数字：两向都要有
        assert!((w('中', 'A') - m.font_size * PANGU_GAP).abs() < 0.01);
        assert!((w('A', '中') - m.font_size * PANGU_GAP).abs() < 0.01);
        assert!((w('文', '2') - m.font_size * PANGU_GAP).abs() < 0.01);
        // 汉字 ↔ 汉字、拉丁 ↔ 拉丁、汉字 ↔ 标点：都不加
        assert_eq!(w('中', '文'), 0.0);
        assert_eq!(w('A', 'B'), 0.0);
        assert_eq!(w('中', ','), 0.0);
        assert_eq!(w(' ', '中'), 0.0);
        // 行首没有前一个字
        assert_eq!(m.gap(None, 'A', p), 0.0);
        // 关掉开关就一律没有
        let off = Metrics {
            pangu: false,
            ..Metrics::default()
        };
        assert_eq!(off.gap(Some('中'), 'A', p), 0.0);
        // 代码样式里不加（代码是原样对齐的）
        let code = Style {
            code: true,
            ..Style::PLAIN
        };
        assert_eq!(m.gap(Some('中'), 'A', code), 0.0);
    }

    #[test]
    fn pangu_caret_positions_round_trip() {
        // 关键回归：加了空隙之后，每个字节位置「算 x」和「按 x 找字节」必须仍然对得上，
        // 否则点字、拖选区、上下移都会偏。
        let m = Metrics {
            max_width: 120.0,
            ..Metrics::default()
        };
        let text = "中文和 English 混排 测试 123 结束，再来一遍 abc 变 DEF 的句子";
        let block = Block::new(1, BlockKind::Paragraph, text);
        let l = layout_block(&block, &m, &[]);
        assert!(l.lines.len() > 1, "这段在 120px 宽里必须折行");
        for (li, line) in l.lines.iter().enumerate() {
            let mut b = line.start;
            let mut prev_x = -1.0f32;
            while b <= line.end {
                let x = l.x_of(b, &block, &m);
                assert!(x >= prev_x - 0.01, "x 必须单调：{b} {x} < {prev_x}");
                prev_x = x;
                // 右键头跨过折行点读到的是下一行行首，跳过这种边界
                if b >= line.end {
                    break;
                }
                let next = b + block.text[b..].chars().next().unwrap().len_utf8();
                // 取 30% 位置而不是正中：正中是两个字节的等距点，取近谁都不算错
                let mid = l.x_of(b, &block, &m) * 0.7 + l.x_of(next, &block, &m) * 0.3;
                let base = l.x_of(line.start, &block, &m);
                let hit = l.byte_at_x(li, mid - base, &block, &m);
                assert_eq!(
                    hit,
                    b,
                    "行 {li} 第 {b} 字节处点中 {hit}（start={} end={} x_b={} x_next={} mid={} base={}）",
                    line.start,
                    line.end,
                    l.x_of(b, &block, &m),
                    l.x_of(next, &block, &m),
                    mid,
                    base
                );
                b = next;
            }
        }
    }

    #[test]
    fn punct_squeeze_only_closing_punctuation() {
        let m = Metrics::default();
        let p = Style::PLAIN;
        let em = m.font_size;
        // 收尾标点压掉半格
        for c in ['，', '。', '、', '：', '；', '！', '？', '）', '》', '」'] {
            assert!(
                (m.squeeze(c, p) + em * PUNCT_SQUEEZE).abs() < 0.01,
                "{c} 应当压半格"
            );
        }
        // 开引号/开括号、普通汉字、西文标点都不压（压左侧要移动字形，不是改推进宽度）
        for c in ['「', '『', '（', '《', '中', 'A', ',', '.', ' '] {
            assert_eq!(m.squeeze(c, p), 0.0, "{c} 不该压");
        }
        // 代码样式里不压
        let code = Style {
            code: true,
            ..Style::PLAIN
        };
        assert_eq!(m.squeeze('，', code), 0.0);
        // 关掉开关就一律不压
        let off = Metrics {
            punct: false,
            ..Metrics::default()
        };
        assert_eq!(off.squeeze('，', p), 0.0);
    }

    #[test]
    fn punct_squeeze_shortens_line_and_keeps_caret_aligned() {
        // 挤压改的是推进宽度，所以行宽要真的变短，而且「算 x / 按 x 找字节」仍然对得上
        let on = Metrics {
            max_width: 2000.0,
            ..Metrics::default()
        };
        let off = Metrics {
            max_width: 2000.0,
            punct: false,
            ..Metrics::default()
        };
        let text = "排版、断行、避头尾，这三件事都得照顾到。";
        let block = Block::new(1, BlockKind::Paragraph, text);
        let a = layout_block(&block, &on, &[]);
        let b = layout_block(&block, &off, &[]);
        // 一段话只排一行（宽度给足），直接比这一行的宽度：挤压后必须更短
        let wa: f32 = a.lines.iter().map(|l| l.width).fold(0.0, f32::max);
        let wb: f32 = b.lines.iter().map(|l| l.width).fold(0.0, f32::max);
        assert!(wa < wb - 1.0, "开了挤压应当更短：{wa} vs {wb}");
        // 4 个收尾标点（、、，。）× 半格
        assert!((wb - wa - 4.0 * on.font_size * PUNCT_SQUEEZE).abs() < 0.5);

        for (li, line) in a.lines.iter().enumerate() {
            let mut pos = line.start;
            while pos < line.end {
                let next = pos + block.text[pos..].chars().next().unwrap().len_utf8();
                let base = a.x_of(line.start, &block, &on);
                let mid = a.x_of(pos, &block, &on) * 0.7 + a.x_of(next, &block, &on) * 0.3;
                let hit = a.byte_at_x(li, mid - base, &block, &on);
                assert_eq!(hit, pos, "行 {li} 第 {pos} 字节处点中 {hit}");
                pos = next;
            }
        }
    }

    #[test]
    fn punct_squeeze_splits_after_the_mark() {
        // 挤压要求「标点单独成片、后一个字另起一片」，否则字形仍按字体自带的全角推进画
        let m = Metrics {
            max_width: 900.0,
            ..Metrics::default()
        };
        let block = Block::new(1, BlockKind::Paragraph, "断行、避头尾");
        let l = layout_block(&block, &m, &[]);
        let texts: Vec<(usize, usize)> = l.lines[0]
            .pieces
            .iter()
            .filter_map(|p| match *p {
                Piece::Text { start, end, .. } => Some((start, end)),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 2, "实际 {texts:?}");
        // 「断行、」一片（6 字节：断 3 + 行 3 + 、 3 = 9），后半从「避」起
        assert_eq!(texts[0].0, 0);
        assert_eq!(block.text[texts[1].0..].chars().next().unwrap(), '避');
    }

    #[test]
    fn table_cells_never_get_punct_squeeze() {
        let m = Metrics::default();
        let cell = "情况、说明";
        let plain = cell
            .chars()
            .map(|c| m.char_width(c, Style::PLAIN, 1.0))
            .sum::<f32>();
        let squeezed = cell
            .chars()
            .map(|c| m.advance(None, c, Style::PLAIN, 1.0))
            .sum::<f32>();
        assert!(squeezed < plain);
        assert_eq!(m.without_pangu().squeeze('、', Style::PLAIN), 0.0);
    }

    #[test]
    fn pangu_splits_pieces_at_boundary() {
        // 空隙要靠片段断开落地：中英交界处应当多出一个 Piece::Text
        let m = Metrics {
            max_width: 900.0,
            ..Metrics::default()
        };
        let block = Block::new(1, BlockKind::Paragraph, "中文English混排");
        let l = layout_block(&block, &m, &[]);
        let texts: Vec<(usize, usize)> = l.lines[0]
            .pieces
            .iter()
            .filter_map(|p| match *p {
                Piece::Text { start, end, .. } => Some((start, end)),
                _ => None,
            })
            .collect();
        // 断成 3 段：中文 / English / 混排（后两段之间也断）
        assert_eq!(texts.len(), 3, "实际 {texts:?}");
        assert_eq!(texts[0].0, 0);
        // 关掉开关就整行一段
        let off = Metrics {
            max_width: 900.0,
            pangu: false,
            ..Metrics::default()
        };
        let l2 = layout_block(&block, &off, &[]);
        assert_eq!(l2.lines[0].pieces.len(), 1);
    }

    #[test]
    fn set_font_size_relayouts_and_grows_heights() {
        // 字号放大 50%，每块的行高也应当跟着涨，说明缓存被整体重建了（而不是留着旧高度）
        let m = Metrics {
            max_width: 200.0,
            ..Metrics::default()
        };
        let blocks = vec![
            Block::new(1, BlockKind::Paragraph, "一段文字"),
            Block::new(2, BlockKind::Heading(1), "标题"),
        ];
        let mut cache = LayoutCache::new(m);
        // 先排一遍，让高度表有值
        for (i, b) in blocks.iter().enumerate() {
            cache.relayout(i, b);
        }
        let before: f64 = (0..blocks.len()).map(|i| cache.height_of(i)).sum();
        cache.set_font_size(Metrics::default().font_size * 1.5, &blocks);
        // 字号变了只清缓存、高度暂时还是旧值；真正重建靠 warm（视图层每帧调）
        assert!(cache.pending_count() > 0, "改字号后要排队重排");
        while cache.warm(&blocks, u64::MAX) {}
        assert_eq!(cache.pending_count(), 0);
        let after: f64 = (0..blocks.len()).map(|i| cache.height_of(i)).sum();
        assert!(after > before * 1.2, "before={before} after={after}");
        // 再设回原字号应当回到原来的高度
        cache.set_font_size(Metrics::default().font_size, &blocks);
        while cache.warm(&blocks, u64::MAX) {}
        let back: f64 = (0..blocks.len()).map(|i| cache.height_of(i)).sum();
        assert!((back - before).abs() < 0.5, "before={before} back={back}");
    }

    #[test]
    fn dragged_col_widths_override_measure_and_restore() {
        let m = Metrics {
            max_width: 600.0,
            ..Metrics::default()
        };
        let blocks = vec![Block::new(
            7,
            BlockKind::Table,
            "阶段\t要做的事\t状态\n记录\t留下真正要解决的问题\t已完成",
        )];
        let mut cache = LayoutCache::new(m);
        let auto = cache.relayout(0, &blocks[0]);
        let auto_w = auto.table.as_ref().expect("表格").col_w.clone();
        assert_eq!(auto_w.len(), 3);

        // 拖列宽：第一列拉宽、第三列收窄，总宽保持
        let total: f32 = auto_w.iter().sum();
        let dragged = vec![auto_w[0] + 120.0, auto_w[1], auto_w[2] - 120.0];
        assert!(cache.set_col_widths(0, dragged.clone(), &blocks));
        let after = cache.get(0, &blocks[0]);
        let w = after.table.as_ref().expect("表格").col_w.clone();
        assert!((w[0] - dragged[0]).abs() < 0.5, "第一列 {}", w[0]);
        assert!((w[2] - dragged[2]).abs() < 0.5, "第三列 {}", w[2]);
        assert!((w.iter().sum::<f32>() - total).abs() < 0.5, "总宽应保持");
        assert!(cache.has_col_widths(&blocks[0]));

        // 双击回到自动：宽度与最初一致
        assert!(cache.clear_col_widths(0, &blocks));
        let back = cache.get(0, &blocks[0]);
        let w2 = back.table.as_ref().expect("表格").col_w.clone();
        for (a, b) in auto_w.iter().zip(&w2) {
            assert!((a - b).abs() < 0.5, "auto={a} back={b}");
        }
        assert!(!cache.has_col_widths(&blocks[0]));
    }

    #[test]
    fn cell_markdown_becomes_styled_spans() {
        // 单元格里的 `**粗**` / `` `码` `` 要剥成样式段，不能留着星号给用户看
        let m = Metrics {
            max_width: 800.0,
            ..Metrics::default()
        };
        let block = Block::new(1, BlockKind::Table, "项目\t说明\n**粗体**\t`码`");
        let l = layout_block(&block, &m, &[]);
        let t = l.table.expect("表格要有排版结果");
        let c0 = t.cell(1, 0).expect("第一格");
        assert_eq!(c0.lines.len(), 1);
        assert_eq!(c0.lines[0].spans.len(), 1, "同一样式的字要合成一段");
        assert!(c0.lines[0].spans[0].style.bold);
        assert_eq!(c0.lines[0].spans[0].text, "粗体");
        let c1 = t.cell(1, 1).expect("第二格");
        assert!(c1.lines[0].spans[0].style.code);
        assert_eq!(c1.lines[0].spans[0].text, "码");
        // 表头是纯文本，仍然是单段
        assert_eq!(t.cell(0, 0).unwrap().lines[0].spans[0].text, "项目");
    }

    #[test]
    fn long_cell_wraps_and_grows_its_row() {
        // 超宽不再截断加 `…`：折行 + 撑高这一行
        let m = Metrics {
            max_width: 220.0,
            ..Metrics::default()
        };
        let block = Block::new(
            1,
            BlockKind::Table,
            "标题\n这一格的文字故意写得很长，超过列宽之后应当折成好几行，而不是被截断成省略号",
        );
        let l = layout_block(&block, &m, &[]);
        let t = l.table.expect("表格要有排版结果");
        let c = t.cell(1, 0).expect("第一格");
        assert!(
            c.lines.len() >= 2,
            "长格应该折行，实际 {} 行",
            c.lines.len()
        );
        assert!(
            t.row_hs[1] > t.row_h,
            "折行后行高要撑开：row_hs={:?} row_h={}",
            t.row_hs,
            t.row_h
        );
        // 行顶要接着上一行，不能叠在一起
        assert!((t.row_y[1] - t.row_hs[0]).abs() < 0.01);
        // 总高 = 各行高之和 + 块间距
        let sum: f32 = t.row_hs.iter().sum();
        assert!((l.height - (sum + m.block_gap)).abs() < 0.01);
    }

    #[test]
    fn caret_and_hit_follow_the_wrapped_line_inside_a_cell() {
        let m = Metrics {
            max_width: 220.0,
            ..Metrics::default()
        };
        let tsv = "标题\n这一格的文字故意写得很长，超过列宽之后应当折成好几行";
        let block = Block::new(1, BlockKind::Table, tsv);
        let l = layout_block(&block, &m, &[]);
        let t = l.table.expect("表格要有排版结果");
        let c = t.cell(1, 0).expect("第一格").clone();
        assert!(c.lines.len() >= 2);
        // 第二行第一个字：光标应当落在「行顶 + 留白 + 一行行高」
        let plain2 = c.lines[1].start;
        let src2 = c.src_of[plain2];
        let (dy, _) = t.caret_in_cell(1, 0, src2, &m, crate::model::Align::Left);
        let want = t.row_y[1] + t.vpad + t.cell_lh;
        assert!((dy - want).abs() < 0.01, "dy={dy} want={want}");
        // 命中同一位置应当回到同一个字节（±1 个字）。注意 `src_of` 是相对单元格的，
        // `byte_at` 返回的是整段 TSV 的绝对偏移，要加上单元格起点再比
        let (cell_start, _) = TableLayout::cell_text(tsv, 1, 0);
        let byte = t.byte_at(tsv, 1, dy - t.row_y[1] + 1.0, 0.0, &m);
        let want_byte = cell_start + src2;
        assert!(
            byte >= want_byte && byte <= want_byte + 4,
            "byte={byte} want={want_byte}"
        );
    }

    #[test]
    fn caret_inside_markers_snaps_to_the_neighbouring_char() {
        // `**a**b`：源坐标 0/2 都该落在纯文本 0 上，3 落在 1 上
        let m = Metrics::default();
        let block = Block::new(1, BlockKind::Table, "**a**b");
        let l = layout_block(&block, &m, &[]);
        let t = l.table.expect("表格要有排版结果");
        let c = t.cell(0, 0).expect("第一格");
        assert_eq!(c.plain_of(0), 0);
        assert_eq!(c.plain_of(2), 0);
        assert_eq!(c.plain_of(3), 1);
        assert_eq!(c.plain_of(6), 2);
    }

    #[test]
    fn nested_quote_steps_right_per_level() {
        // 引用层数也走 nest：`> > x` 比 `> x` 右移一级
        let m = Metrics {
            max_width: 200.0,
            ..Metrics::default()
        };
        let sx = |l: &ParaLayout| -> f32 {
            l.lines
                .first()
                .and_then(|ln| ln.pieces.first())
                .map(|p| p.x())
                .unwrap_or(0.0)
        };
        let mut b = Block::new(1, BlockKind::Quote, "引用正文");
        let one = layout_block(&b, &m, &[]);
        b.indent = 2;
        let three = layout_block(&b, &m, &[]);
        assert!(sx(&one).abs() < 0.001);
        assert!(
            (sx(&three) - NEST_STEP * 2.0).abs() < 0.01,
            "两层引用应右移 {}，实际 {}",
            NEST_STEP * 2.0,
            sx(&three)
        );
    }

    #[test]
    fn nested_item_starts_after_the_nest_step_and_wraps_narrower() {
        // 缩进一级：首行起点右移 NEST_STEP，可排宽度同步变窄
        let m = Metrics {
            max_width: 200.0,
            ..Metrics::default()
        };
        let mut flat = Block::new(1, BlockKind::Bullet, "一段足够长的列表项文字用来触发折行");
        let mut deep = flat.clone();
        deep.indent = 2;
        flat.indent = 0;
        let lf = layout_block(&flat, &m, &[]);
        let ld = layout_block(&deep, &m, &[]);
        let first_x = |l: &ParaLayout| {
            l.lines
                .iter()
                .flat_map(|line| line.pieces.iter())
                .filter_map(|p| match p {
                    Piece::Text { x, .. } => Some(*x),
                    _ => None,
                })
                .fold(f32::INFINITY, f32::min)
        };
        assert!((first_x(&lf) - 0.0).abs() < 0.01, "顶格首行应从 0 开始");
        assert!(
            (first_x(&ld) - NEST_STEP * 2.0).abs() < 0.01,
            "缩进两级应右移 {}，实际 {}",
            NEST_STEP * 2.0,
            first_x(&ld)
        );
        // 宽度变窄 ⇒ 折行更多、总高更高（内容一样）
        assert!(
            ld.lines.len() > lf.lines.len(),
            "flat={} deep={}",
            lf.lines.len(),
            ld.lines.len()
        );
    }

    #[test]
    fn folded_code_block_keeps_only_its_header() {
        // 折叠 = 排版不给它文本行，只留头部那条；展开后高度必须原样回来
        let m = Metrics {
            max_width: 200.0,
            ..Metrics::default()
        };
        let mut body = String::new();
        for i in 0..8 {
            body.push_str(&format!("let a{i} = {i};\n"));
        }
        let blocks = vec![Block::new(
            1,
            BlockKind::CodeFence(Some(crate::model::Lang::Rust)),
            body,
        )];
        let mut cache = LayoutCache::new(m.clone());
        cache.relayout(0, &blocks[0]);
        let open_h = cache.height_of(0);
        let open_lines = cache.get(0, &blocks[0]).lines.len();
        assert!(open_lines >= 8, "打开时应有 8 行以上，实际 {open_lines}");

        // 点一下折叠
        let folded = cache.toggle_fold(0, &blocks);
        assert!(folded);
        let closed = cache.get(0, &blocks[0]);
        assert!(closed.lines.is_empty(), "折叠后不该有文本行");
        assert!(closed.header > 0.0, "折叠后要留出头部高度");
        let closed_h = cache.height_of(0);
        assert!(
            closed_h < open_h * 0.35,
            "折叠后应明显变矮：open={open_h} closed={closed_h}"
        );
        // 前缀高度也要跟着变，否则下面的块会画错位置
        assert!((cache.total_height() - closed_h).abs() < 0.01);

        // 再展开
        assert!(!cache.toggle_fold(0, &blocks));
        assert_eq!(cache.get(0, &blocks[0]).lines.len(), open_lines);
        assert!((cache.height_of(0) - open_h).abs() < 0.01);
    }

    #[test]
    fn code_block_leaves_room_for_header() {
        // 头部高度必须是额外的：代码行不能压在后来的标签条上
        let block = Block::new(1, BlockKind::CodeFence(None), "fn main() {}\n");
        let l = layout_block(&block, &Metrics::default(), &[]);
        assert!(l.header > 0.0);
        let line_h: f32 = l.lines.iter().map(|x| x.h).sum();
        assert!((l.height - (l.header + line_h + Metrics::default().block_gap)).abs() < 0.01);
    }

    #[test]
    fn heading_wraps_without_continuation_indent() {
        // 每个字符固定 10 宽，行宽上限 100：标题续行不缩进就该塞满整行
        let m = Metrics {
            max_width: 100.0,
            continuation_indent: 18.0,
            ..Metrics::default()
        }
        .with_measure(|_| 10.0);
        let text: String = "中".repeat(30);
        let h = Block::new(1, BlockKind::Heading(1), text.clone());
        let lh = layout_block(&h, &m, &[]);
        assert!(lh.lines.len() > 1, "这段标题应该折行");
        let hs = Metrics::scale_for(BlockKind::Heading(1));
        let cap = 100.0 / (10.0 * hs);
        for (i, line) in lh.lines.iter().enumerate() {
            let chars = (line.end - line.start) / 3; // 中 是 3 字节
            let expect = if i + 1 == lh.lines.len() {
                chars
            } else {
                cap.floor() as usize
            };
            assert_eq!(chars, expect, "标题第 {i} 行应塞满整行（不悬挂缩进）");
        }

        // 正文的续行要少塞一些：可用宽度被缩进吃掉
        let p = Block::new(2, BlockKind::Paragraph, text);
        let lp = layout_block(&p, &m, &[]);
        let ps = Metrics::scale_for(BlockKind::Paragraph);
        let per = 10.0 * ps;
        let cap_p = ((100.0 - 18.0 * ps) / per).floor() as usize;
        let second = &lp.lines[1];
        assert_eq!(
            (second.end - second.start) / 3,
            cap_p,
            "正文续行按 (行宽 - 缩进) 断行"
        );
    }

    #[test]
    fn x_of_and_byte_at_x_are_inverse_on_a_line() {
        let m = Metrics::default();
        let b = Block::new(1, BlockKind::Paragraph, "abcdef");
        let l = layout_block(&b, &m, &[]);
        for (i, _) in b.text.char_indices() {
            let x = l.x_of(i, &b, &m);
            let back = l.byte_at_x(0, x, &b, &m);
            assert_eq!(back, i, "x={x} 应还原回字节 {i}");
        }
    }

    #[test]
    fn empty_block_still_has_one_line() {
        let b = Block::new(1, BlockKind::Paragraph, "");
        let l = layout_block(&b, &Metrics::default(), &[]);
        assert_eq!(l.lines.len(), 1);
        assert!(l.height > 0.0);
    }

    #[test]
    fn long_text_wraps() {
        let text = "这是一个很长的中文段落".repeat(60);
        let b = Block::new(1, BlockKind::Paragraph, text);
        let l = layout_block(&b, &Metrics::default(), &[]);
        assert!(l.lines.len() > 10, "lines = {}", l.lines.len());
    }

    #[test]
    fn widest_line_respects_limit() {
        let text = "abcdefghij ".repeat(400);
        let m = Metrics::default();
        let b = Block::new(1, BlockKind::Paragraph, text);
        let l = layout_block(&b, &m, &[]);
        assert!(l.width <= m.max_width + 0.001, "width = {}", l.width);
    }

    #[test]
    fn open_bracket_never_ends_a_line() {
        // 版心刚好放得下「10 个汉字 + 一个（」，再下一个字就溢出：
        // 断点会落在「（」后面，避尾要把「（」推到下一行
        let m = Metrics {
            max_width: 17.0 * 11.0,
            ..Metrics::default()
        };
        let b = Block::new(1, BlockKind::Paragraph, "零一二三四五六七八九（十一）");
        let l = layout_block(&b, &m, &[]);
        assert!(l.lines.len() >= 2, "应当折行");
        for line in &l.lines {
            let seg = &b.text[line.start..line.end];
            let last = seg.chars().next_back().unwrap();
            assert!(!no_line_end(last), "行尾不能是 {last:?}：{seg}");
        }
        // 第二行以开括号开头（它只是行尾禁则，不是行首禁则）
        let second = &b.text[l.lines[1].start..l.lines[1].end];
        assert!(second.starts_with('（'), "第二行 = {second}");
    }

    #[test]
    fn pull_off_line_end_keeps_progress() {
        // 整行只有一个「（」：推不动就原样返回，不能推到行首之前（否则死循环）
        assert_eq!(pull_off_line_end("（abc", 0, "（".len()), "（".len());
        // 正常情况：把「（」推给下一行
        assert_eq!(pull_off_line_end("ab（cd", 0, "ab（".len()), "ab".len());
        // 行尾不是禁则字符：不动
        assert_eq!(pull_off_line_end("abcd", 0, 3), 3);
    }

    #[test]
    fn continuation_indent_shrinks_continuation_lines() {
        let text = "这是一个很长的中文段落".repeat(40);
        let plain = Metrics::default();
        let indented = Metrics {
            continuation_indent: 24.0,
            ..Metrics::default()
        };
        let b = Block::new(1, BlockKind::Paragraph, text.clone());
        let a = layout_block(&b, &plain, &[]);
        let c = layout_block(&b, &indented, &[]);
        // 续行缩进吃掉可用宽度，行数只会变多，且任何一行都不超版心
        assert!(c.lines.len() >= a.lines.len());
        assert!(c.width <= indented.max_width + 0.001, "width = {}", c.width);
        // 代码块不受续行缩进影响
        let code = Block::new(
            2,
            BlockKind::CodeFence(Some(crate::model::Lang::Rust)),
            text,
        );
        let cl = layout_block(&code, &indented, &[]);
        let cp = layout_block(&code, &plain, &[]);
        assert_eq!(cl.lines.len(), cp.lines.len());
    }

    #[test]
    fn image_block_scales_to_content_width_and_keeps_ratio() {
        let m = Metrics::default();
        let mut b = Block::new(1, BlockKind::Image, "./shot.png");
        b = b.with_image(1000.0, 500.0);
        let l = layout_block(&b, &m, &[]);
        assert!(l.lines.is_empty(), "图片块不该产生文本行");
        assert!((l.width - m.max_width).abs() < 0.01);
        assert!((l.height - (m.max_width * 0.5 + m.block_gap)).abs() < 0.01);

        // 比版心窄的图不放大
        let mut small = Block::new(2, BlockKind::Image, "./s.png");
        small = small.with_image(200.0, 100.0);
        let ls = layout_block(&small, &m, &[]);
        assert!((ls.width - 200.0).abs() < 0.01);

        // 不知道尺寸时按 2:1 兜底，不能塌成 0 高
        let unknown = Block::new(3, BlockKind::Image, "./x.png");
        let lu = layout_block(&unknown, &m, &[]);
        assert!(lu.height > 100.0);
    }

    #[test]
    fn inline_image_occupies_its_own_line() {
        use crate::model::InlineImage;
        let m = Metrics::default();
        let mut b = Block::new(1, BlockKind::Paragraph, "前文\u{FFFC}后文");
        b.images = vec![InlineImage {
            pos: "前文".len(),
            url: "a.png".into(),
            alt: String::new(),
            size: Some((1000.0, 500.0)),
        }];
        let l = layout_block(&b, &m, &[]);
        assert_eq!(l.lines.len(), 3, "文字 / 图片 / 文字 各一行");
        assert!(!l.lines[0].is_object());
        assert!(l.lines[1].is_object());
        assert!((l.lines[1].h - (m.max_width * 0.5 + OBJ_VGAP)).abs() < 0.01);
        assert!(!l.lines[2].is_object());
        // 总高度 = 两行文字 + 图片高（含留白）+ 块间距
        let lh = m.line_height();
        assert!((l.height - (lh * 2.0 + m.max_width * 0.5 + OBJ_VGAP + m.block_gap)).abs() < 0.01);
    }

    #[test]
    fn small_inline_image_shares_line_with_text() {
        use crate::model::InlineImage;
        let m = Metrics::default();
        let mut b = Block::new(1, BlockKind::Paragraph, "前文\u{FFFC}后文");
        b.images = vec![InlineImage {
            pos: "前文".len(),
            url: "a.png".into(),
            alt: String::new(),
            size: Some((60.0, 30.0)),
        }];
        let l = layout_block(&b, &m, &[]);
        assert_eq!(l.lines.len(), 1, "小图应该和文字同一行");
        let line = &l.lines[0];
        assert!(!line.is_object());
        assert_eq!(line.pieces.len(), 3, "文本 / 图片 / 文本");
        match line.pieces[0] {
            Piece::Text { start, end, x } => {
                assert_eq!((start, end), (0, "前文".len()));
                assert_eq!(x, 0.0);
            }
            _ => panic!("第一段应该是文本"),
        }
        match line.pieces[1] {
            Piece::Image { pos, x, w, h } => {
                assert_eq!(pos, "前文".len());
                assert!((w - 60.0).abs() < 0.01 && (h - 30.0).abs() < 0.01);
                assert!(x >= 30.0, "图片接在文字后面");
            }
            _ => panic!("第二段应该是图片"),
        }
        match line.pieces[2] {
            Piece::Text { start, x, .. } => {
                assert_eq!(start, "前文".len() + 3);
                assert!(x > line.pieces[1].x() + 60.0, "文字接在图片后面，留出间隙");
            }
            _ => panic!("第三段应该是文本"),
        }
        // 行高不会低于图片高度，也不会低于正常行高
        assert!(line.h >= f32::max(m.line_height(), 30.0) - 0.01);
        assert!(line.width <= m.max_width + 0.01);
    }

    #[test]
    fn wide_inline_image_still_gets_its_own_line() {
        use crate::model::InlineImage;
        let m = Metrics::default();
        let mut b = Block::new(1, BlockKind::Paragraph, "前文\u{FFFC}后文");
        b.images = vec![InlineImage {
            pos: "前文".len(),
            url: "a.png".into(),
            alt: String::new(),
            size: Some((600.0, 300.0)),
        }];
        let l = layout_block(&b, &m, &[]);
        assert_eq!(l.lines.len(), 3);
        assert!(l.lines[1].is_object());
    }

    #[test]
    fn fenwick_prefix_and_lower_bound() {
        let mut f = Fenwick::new(4);
        for i in 0..4 {
            f.add(i, 10.0);
        }
        assert_eq!(f.prefix(0), 0.0);
        assert_eq!(f.prefix(2), 20.0);
        assert_eq!(f.total(), 40.0);
        assert_eq!(f.lower_bound(0.0), 0);
        assert_eq!(f.lower_bound(10.0), 1);
        assert_eq!(f.lower_bound(25.0), 2);
    }

    #[test]
    fn cache_only_lays_out_dirty_block() {
        let mut cache = LayoutCache::new(Metrics::default());
        let blocks: Vec<Block> = (0..1000)
            .map(|i| Block::new(i as u64, BlockKind::Paragraph, "一行普通文字"))
            .collect();
        cache.sync_len(blocks.len());
        for (i, b) in blocks.iter().enumerate() {
            cache.get(i, b);
        }
        let ops_after_full = cache.layout_ops;
        assert_eq!(ops_after_full, 1000);

        // 只改中间一块
        let mut b = blocks[500].clone();
        b.text = "改过的一行文字".into();
        b.runs = vec![crate::model::Run {
            len: b.text.len(),
            style: crate::model::Style::PLAIN,
        }];
        cache.relayout(500, &b);
        assert_eq!(cache.layout_ops, ops_after_full + 1);
    }

    #[test]
    fn visible_is_proportional_to_viewport_not_doc() {
        let mut cache = LayoutCache::new(Metrics::default());
        let blocks: Vec<Block> = (0..20_000)
            .map(|i| {
                Block::new(
                    i as u64,
                    BlockKind::Paragraph,
                    "这是一段普通长度的中文内容，用于测试视口查询。",
                )
            })
            .collect();
        cache.sync_len(blocks.len());
        // 高度表必须是真实的（`visible` 靠前缀和定位，这一步测试里手工排全量）
        for (i, b) in blocks.iter().enumerate() {
            cache.relayout(i, b);
        }
        let vis = cache.visible(&blocks, 20_000.0, 900.0);
        assert!(!vis.is_empty());
        assert!(vis.len() < 40, "可见块数 = {}", vis.len());
    }

    /// 首屏只排可见那几屏：队列里还留着一大堆，滚动条先按已知高度算。
    #[test]
    fn warm_until_stops_after_the_first_screens() {
        let mut cache = LayoutCache::new(Metrics::default());
        let blocks: Vec<Block> = (0..5_000)
            .map(|i| {
                Block::new(
                    i as u64,
                    BlockKind::Paragraph,
                    "这是一段普通长度的中文内容，用于测试首屏排版。",
                )
            })
            .collect();
        cache.sync_len(blocks.len());
        cache.invalidate_all(blocks.len());
        let done = cache.warm_until(&blocks, 900.0 * 3.0);
        assert!(!done, "五千块不可能排完");
        assert!(cache.pending_count() > 4_000, "应该只排了首屏那几十块");
        assert!(cache.total_height() >= 900.0 * 3.0, "首屏高度要够三屏");

        // 接着按预算补，最终必须收敛到「和全量排一模一样」
        let mut guard = 0;
        while cache.warm(&blocks, u64::MAX) {
            guard += 1;
            assert!(guard < 10, "warm 不应该死循环");
        }
        assert_eq!(cache.pending_count(), 0);
        let mut full = LayoutCache::new(Metrics::default());
        full.sync_len(blocks.len());
        for (i, b) in blocks.iter().enumerate() {
            full.relayout(i, b);
        }
        assert!(
            (cache.total_height() - full.total_height()).abs() < 0.01,
            "补排完的总高度必须和全量排版一致"
        );
    }

    /// 跳转前用 `warm_to_index` 兑现目标块的 y：否则未排块高度是 0，会算到很前面。
    #[test]
    fn warm_to_index_makes_the_target_y_trustworthy() {
        let mut cache = LayoutCache::new(Metrics::default());
        let blocks: Vec<Block> = (0..3_000)
            .map(|i| {
                Block::new(
                    i as u64,
                    BlockKind::Paragraph,
                    "一段用于测试跳转定位的正文内容。",
                )
            })
            .collect();
        cache.sync_len(blocks.len());
        cache.invalidate_all(blocks.len());
        cache.warm_until(&blocks, 1800.0);

        let target = 2_500;
        let real = {
            let mut full = LayoutCache::new(Metrics::default());
            full.sync_len(blocks.len());
            for (i, b) in blocks.iter().enumerate() {
                full.relayout(i, b);
            }
            full.y_of(target)
        };
        assert!(
            cache.y_of(target) < real / 2.0,
            "没排过的块高度是 0，y 会明显偏小：{} vs {}",
            cache.y_of(target),
            real
        );
        assert!(cache.warm_to_index(&blocks, target));
        assert!(
            (cache.y_of(target) - real).abs() < 0.01,
            "兑现后 y 必须等于全量排版的真值：{} vs {}",
            cache.y_of(target),
            real
        );
    }

    /// 改宽度只清缓存 + 排队，高度表先沿用旧值（滚动条不跳），补排后收敛。
    #[test]
    fn width_change_keeps_old_heights_until_warmed() {
        let m = Metrics {
            max_width: 300.0,
            ..Metrics::default()
        };
        let mut cache = LayoutCache::new(m);
        let text = "一段足够长的中文正文，在窄版心里会折成好几行，用来验证宽度变化。";
        let blocks: Vec<Block> = (0..300)
            .map(|i| Block::new(i as u64, BlockKind::Paragraph, text))
            .collect();
        cache.sync_len(blocks.len());
        for (i, b) in blocks.iter().enumerate() {
            cache.relayout(i, b);
        }
        let before = cache.total_height();

        cache.set_max_width(600.0, &blocks);
        assert_eq!(cache.pending_count(), 300, "改宽度要排队重排");
        assert_eq!(cache.total_height(), before, "补排前先沿用旧高度");

        while cache.warm(&blocks, u64::MAX) {}
        assert!(
            cache.total_height() < before * 0.9,
            "版心变宽后总高度应明显变矮：{} → {}",
            before,
            cache.total_height()
        );
    }
}
