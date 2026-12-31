//! 块级文档模型。
//!
//! 不变量：`Block::text` 是**剥掉 Markdown 标记**的纯文本，
//! `Block::runs` 精确覆盖 `text` 的全部字节（`sum(run.len) == text.len()`）。

/// 行内样式，可叠加。
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
}

impl Style {
    pub const PLAIN: Style = Style {
        bold: false,
        italic: false,
        code: false,
        strike: false,
    };

    pub fn bold() -> Self {
        Style {
            bold: true,
            ..Style::PLAIN
        }
    }

    pub fn with_code(self) -> Self {
        Style { code: true, ..self }
    }

    /// 序列化 / 语法显形用的开标记。顺序固定：code → bold → italic → strike。
    pub fn open_markers(&self) -> String {
        let mut s = String::new();
        if self.code {
            s.push('`');
        }
        if self.bold {
            s.push_str("**");
        }
        if self.italic {
            s.push('*');
        }
        if self.strike {
            s.push_str("~~");
        }
        s
    }

    /// 闭标记，是开标记的逆序。
    pub fn close_markers(&self) -> String {
        let mut s = String::new();
        if self.strike {
            s.push_str("~~");
        }
        if self.italic {
            s.push('*');
        }
        if self.bold {
            s.push_str("**");
        }
        if self.code {
            s.push('`');
        }
        s
    }

    /// 描边/底色等视觉差异由视图层决定，这里只给一个粗粒度权重，
    /// 供度量层区分「粗体略宽」而不必真的加载第二个字体。
    pub fn width_factor(&self) -> f32 {
        if self.code {
            1.0 // 等宽字形宽度由度量层单独处理
        } else if self.bold {
            1.03
        } else {
            1.0
        }
    }
}

/// 一段连续同样式的文本。
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// 字节长度
    pub len: usize,
    pub style: Style,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlockKind {
    Paragraph,
    Heading(u8),
    Bullet,
    /// 任务列表 `- [ ]` / `- [x]`：`bool` 是勾选状态。
    /// 勾选框是视图层的装饰，不进 `text`，也不参与偏移量。
    Task(bool),
    Ordered(u64),
    Quote,
    /// 提示块（callout）：`> [!note]` 这一行单独成一个块，`text` 为空。
    ///
    /// 正文写在**后面几行**的普通 `Quote` 块里——和 Obsidian / GitHub 的写法一致，
    /// 也让「一行一块」的模型不用为一个块造多行文本。`source` 保留原始行，
    /// 没编辑过就一字节不差写回；改过则重新长成 `> [!note]`。
    Callout(CalloutKind),
    CodeFence(Option<Lang>),
    /// 独占一块的行间公式 `$$...$$`：`text` 里是 LaTeX 源码（剥掉 `$$`）。
    /// 排版层把它解析成表达式树自己画（见 [`crate::math`]），
    /// 光标进去时退回显示源码——和 Typora 一样。
    Math,
    ThematicBreak,
    /// 独占一行的图片。`text` 存 URL，原始 `![alt](url)` 留在 `source` 里。
    /// 图片是**块级对象**：排版时按版心缩放、高度计入块高，不参与文本偏移。
    Image,
    /// GFM 表格：`text` 为空，网格数据挂在 `Block.table` 上。
    /// 表格是**块级对象**，第一版只读：光标不进单元格，编辑一律拒收。
    Table,
    /// 脚注定义行 `[^1]: 说明文字`。和链接定义一样：留在文档里才能原样写回，
    /// 排版高度为 0、不绘制。
    FootnoteDef,
    /// 链接定义行 `[标签]: url`。
    ///
    /// 这一行在 Typora 里是不可见的，但**必须留在文档里**才能一字节不差写回，
    /// 所以它仍是一个块（`text`/`source` 都是原始行），只是排版高度为 0、不绘制。
    LinkDef,
    /// 「解析不了的块级语法」原样保留（借 Velotype 的做法）。
    ///
    /// 触发条件只挑**确定是扩展语法**的写法，避免误伤普通段落：
    /// `:::note` 这类自定义容器围栏、`!!! note` 这类 MkDocs 提示块、
    /// `<!-- ... -->` HTML 注释块。这些内容按「一行一块」、「`text` 就是原始行」
    /// 存进来，排版与绘制都当普通文字显示（不解析行内标记），
    /// 写回时逐行原样输出——**保存永远不会改写用户的原话**。
    Raw,
}

/// 提示块的种类：`> [!note]` 里的那个词。
///
/// 只认 GitHub / Obsidian 共同的那五个；别的一律当普通引用，
/// 免得把 `> [!todo]` 这种个人习惯写法当成语法吃掉。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CalloutKind {
    Note,
    Tip,
    Warning,
    Caution,
    Important,
}

impl CalloutKind {
    /// 写回原文用的词（全小写，和用户输入无关——只在重新生成时用到）
    pub fn as_str(self) -> &'static str {
        match self {
            CalloutKind::Note => "note",
            CalloutKind::Tip => "tip",
            CalloutKind::Warning => "warning",
            CalloutKind::Caution => "caution",
            CalloutKind::Important => "important",
        }
    }

    /// 从 `> [!xxx]` 里那个词认出来（大小写不敏感）
    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "note" => Some(CalloutKind::Note),
            "tip" => Some(CalloutKind::Tip),
            "warning" => Some(CalloutKind::Warning),
            "caution" => Some(CalloutKind::Caution),
            "important" => Some(CalloutKind::Important),
            _ => None,
        }
    }

    pub const ALL: [CalloutKind; 5] = [
        CalloutKind::Note,
        CalloutKind::Tip,
        CalloutKind::Warning,
        CalloutKind::Caution,
        CalloutKind::Important,
    ];

    /// 默认标题（用户没在 `> [!note] 自定义标题` 里写标题时用）。
    ///
    /// 核心层不认语言，这里给中文；界面上的标题由 app 的 `i18n` 按键取，
    /// 只有导出（HTML / docx）用这一个。
    pub fn title(self) -> &'static str {
        match self {
            CalloutKind::Note => "注意",
            CalloutKind::Tip => "提示",
            CalloutKind::Warning => "警告",
            CalloutKind::Caution => "谨慎",
            CalloutKind::Important => "重要",
        }
    }
}

/// 单元格水平对齐，来自分隔行里的冒号（`:---` / `:--:` / `---:`）。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// 表格网格：表头 + 若干行，单元格存纯文本。
///
/// 第一版刻意不做单元格内的行内样式（`**粗体**` 会照原样显示）——
/// 单元格要参与偏移量计算就得再写一套二维的「单元格内字节 → 屏幕 x」映射，
/// 那是编辑阶段的事，先把「解析 → 原样写回 → 渲染」这条链打通。
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    pub aligns: Vec<Align>,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// 总列数：表头、分隔行、数据行取最大值，短行补空串。
    pub fn cols(&self) -> usize {
        let mut n = self.header.len();
        for r in &self.rows {
            n = n.max(r.len());
        }
        n.max(self.aligns.len())
    }

    pub fn cell(&self, row: usize, col: usize) -> &str {
        let src = if row == 0 {
            &self.header
        } else {
            &self.rows[row - 1]
        };
        src.get(col).map(|s| s.as_str()).unwrap_or("")
    }

    pub fn align_of(&self, col: usize) -> Align {
        self.aligns.get(col).copied().unwrap_or(Align::Left)
    }

    /// 网格 → TSV 文本（单元格 `\t` 分隔、行 `\n` 分隔）。
    ///
    /// 表格块的 `Block.text` 就存这个形式：这样光标、选区、撤销、UTF-16 偏移
    /// 全部复用正文那一套，不需要第二套坐标；网格只是文本的一种「视图」。
    pub fn to_tsv(&self) -> String {
        let cols = self.cols();
        let mut out = String::new();
        let mut push_row = |cells: &[String]| {
            for i in 0..cols {
                if i > 0 {
                    out.push('\t');
                }
                out.push_str(cells.get(i).map(|s| s.as_str()).unwrap_or(""));
            }
            out.push('\n');
        };
        let header = self.header.clone();
        push_row(&header);
        for r in &self.rows {
            push_row(r);
        }
        out.pop();
        out
    }

    /// TSV → 网格：第 0 行是表头，短行补空串补成矩形。对齐在 TSV 里没有，由调用方带进来。
    pub fn from_tsv(tsv: &str, aligns: Vec<Align>) -> Table {
        let mut rows = tsv_rows(tsv);
        let cols = tsv_cols(&rows).max(1);
        for r in &mut rows {
            r.resize(cols, String::new());
        }
        let header = if rows.is_empty() {
            vec![String::new(); cols]
        } else {
            rows.remove(0)
        };
        Table {
            aligns,
            header,
            rows,
        }
    }
}

/// TSV 文本 → 单元格矩阵（行优先）。最后一行有没有换行都行。
pub fn tsv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = text
        .split('\n')
        .map(|line| line.split('\t').map(|c| c.to_string()).collect())
        .collect();
    // 结尾换行会多出一行空行，不算一行数据
    if let Some(last) = rows.last() {
        if last.len() == 1 && last[0].is_empty() && rows.len() > 1 {
            rows.pop();
        }
    }
    rows
}

/// TSV 里某一行行列数
pub fn tsv_cols(rows: &[Vec<String>]) -> usize {
    rows.iter().map(|r| r.len()).max().unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Rust,
    Js,
    Python,
    Shell,
    Other,
}

impl Lang {
    pub fn as_str(self) -> &'static str {
        match self {
            Lang::Rust => "rust",
            Lang::Js => "js",
            Lang::Python => "python",
            Lang::Shell => "sh",
            Lang::Other => "",
        }
    }

    pub fn parse(s: &str) -> Lang {
        match s {
            "rust" | "rs" => Lang::Rust,
            "js" | "jsx" | "javascript" | "ts" | "typescript" => Lang::Js,
            "py" | "python" => Lang::Python,
            "sh" | "bash" | "shell" | "zsh" => Lang::Shell,
            _ => Lang::Other,
        }
    }
}

/// 从代码块的原始源码首行取 info string（` ```rust ` → `rust`）。
///
/// 缩进式代码块（首行是四个空格）没有围栏，返回 `None`。
pub fn fence_info_of_raw(raw: &str) -> Option<String> {
    let first = raw.lines().next()?;
    let t = first.trim_start();
    if !t.starts_with("```") {
        return None;
    }
    let info = t.trim_start_matches('`').trim();
    if info.is_empty() {
        None
    } else {
        Some(info.to_string())
    }
}

/// 段落里的一张行内图片。
///
/// 做法是**对象替换字符**：`text` 里对应位置放一个 `U+FFFC`，
/// 图片的 URL 和尺寸挂在旁边这张表里。好处是偏移量（UTF-8/UTF-16/字素簇）
/// 全部沿用原有逻辑，图片在文本里始终"占一个字符"。
#[derive(Clone, Debug, PartialEq)]
pub struct InlineImage {
    /// `U+FFFC` 在 `text` 中的字节位置
    pub pos: usize,
    pub url: String,
    /// `![alt](url)` 里的 alt，写回时原样吐出
    pub alt: String,
    /// 原始像素尺寸；None 表示宿主还没读到
    pub size: Option<(f32, f32)>,
}

/// 对象替换字符
pub const OBJ_CHAR: char = '\u{FFFC}';

/// 行内链接：`text[start..end]` 是可见文字，`href` 是目标。
///
/// 链接不像图片那样需要替换字符——它的文字就是普通文本，只是多挂一个
/// 目标地址，所以用一张区间表来记，排版和偏移量都不用改。
#[derive(Clone, Debug, PartialEq)]
pub struct InlineLink {
    pub start: usize,
    pub end: usize,
    pub href: String,
    /// 链接的书写形式。序列化时要按原样吐回去，否则编辑一段文字会把
    /// `[文字][a]` 改写成 `[文字](url)` —— 内容对、用户写的形状没了。
    pub kind: LinkKind,
}

/// 行内链接的三种写法
#[derive(Clone, Debug, PartialEq)]
pub enum LinkKind {
    /// `[文字](url)`
    Inline,
    /// `[文字][标签]`，标签指向文档里的 `[标签]: url`
    Reference(String),
    /// 裸地址 `https://…`，可见文字就是地址本身
    Bare,
    /// 双链 `[[文档名]]`：只写名字，路径由项目索引去解析。
    /// 可见文字就是名字本身，命名冲突/找不到由视图层提示。
    Wiki,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    pub text: String,
    pub runs: Vec<Run>,
    /// 稳定 id：布局缓存、视图 diff、undo 都靠它定位块
    pub id: u64,
    /// 嵌套层数（0 = 顶格）。列表项、被列表包着的段落靠它缩进；
    /// 解析时按行首空格折算，`Enter` 换行时子项继承父项。
    ///
    /// 这是**排版属性**而不是文本的一部分：Markdown 文本里的缩进仍然留在
    /// `source`/写回结果里，这里只是让渲染和它对齐。
    pub indent: u8,
    /// 原始 Markdown 行（ImportSource）。未编辑的块序列化时原样写回，
    /// 从而保留用户原有的缩进、`*` 还是 `-`、链接写法等细节。
    /// 一旦编辑即置空，改由 `kind + runs` 重新生成。
    pub source: Option<String>,
    /// 图片的原始像素尺寸 `(宽, 高)`。核心层不认识图片格式，这个值由宿主填进来；
    /// 排版只依赖它算保持比例的显示尺寸，不知道就按 2:1 估。
    pub image: Option<(f32, f32)>,
    /// 独占一行图片的 alt 原文（`![alt](url)` 的 `alt`），写回时原样吐出
    pub image_alt: String,
    /// 行内图片（按 `pos` 升序）
    pub images: Vec<InlineImage>,
    /// 行内公式：`U+FFFC` 在 `text` 里的字节位置 → LaTeX 源码。
    /// 和图片共用替换字符，所以偏移量、光标、撤销全都不用第二套坐标。
    pub inline_math: Vec<(usize, String)>,
    /// 行内链接（按 `start` 升序）
    pub links: Vec<InlineLink>,
    /// 表格网格（仅 `BlockKind::Table` 有值）
    pub table: Option<Table>,
    /// 脚注引用：(文本起始字节, 结束字节, 标签)。区间里放的是上标数字（`¹²`），
    /// 原始写法 `[^1]` 记在标签里，写回时按它还原。
    pub footnotes: Vec<(usize, usize, String)>,
    /// 代码围栏的 info string 原文（` ```rust ` 里的 `rust`）。
    ///
    /// `Lang` 只有 5 个档位，`json`/`sql`/`go` 这些都会落到 `Lang::Other`，
    /// 光靠它写回就会把语言名吃掉。这里存原始名字，切语言时也改它。
    pub fence_info: Option<String>,
}

impl Block {
    pub fn new(id: u64, kind: BlockKind, text: impl Into<String>) -> Self {
        let text = text.into();
        let len = text.len();
        let runs = if len == 0 {
            Vec::new()
        } else {
            vec![Run {
                len,
                style: Style::PLAIN,
            }]
        };
        Block {
            kind,
            text,
            runs,
            id,
            indent: 0,
            source: None,
            image: None,
            image_alt: String::new(),
            images: Vec::new(),
            inline_math: Vec::new(),
            links: Vec::new(),
            table: None,
            footnotes: Vec::new(),
            fence_info: None,
        }
    }

    /// 换代码块的语言：`None` = 去掉语言（``` 光板）。
    ///
    /// 两件事一起做：改 `kind`（着色档位）、改 `fence_info`（写回用的原始名字）。
    /// 已经编辑过（`source` 没了）的块不用管；还带着原始源码的块要把首行
    /// ` ```old ` 就地换成 ` ```new `，否则写回时整行还是老语言——
    /// 界面显示已经变了、存盘却没变，这种不一致最难查。
    pub fn set_fence_lang(&mut self, name: Option<&str>) {
        let name = name.map(|s| s.trim()).filter(|s| !s.is_empty());
        self.kind = BlockKind::CodeFence(name.map(Lang::parse));
        self.fence_info = name.map(|s| s.to_string());
        if let Some(src) = &self.source {
            let (first, rest) = match src.split_once('\n') {
                Some((a, b)) => (a.to_string(), Some(b.to_string())),
                None => (src.clone(), None),
            };
            if !first.trim_start().starts_with("```") {
                // 缩进式代码块（四空格）没有围栏行可改：放弃原始源码，
                // 让序列化按 ` ```lang ` 重新生成——切语言本来就意味着它要变成围栏块
                self.source = None;
                return;
            }
            let fence = match name {
                Some(n) => format!("```{n}"),
                None => "```".to_string(),
            };
            // 保留原围栏的缩进
            let indent: String = first.chars().take_while(|c| *c == ' ').collect();
            self.source = Some(match rest {
                Some(r) => format!("{indent}{fence}\n{r}"),
                None => format!("{indent}{fence}"),
            });
        }
    }

    pub fn with_image(mut self, w: f32, h: f32) -> Self {
        self.image = Some((w, h));
        self
    }

    /// 该块被改动：放弃原始源码，之后按模型重新生成。
    pub fn touch(&mut self) {
        self.source = None;
    }

    /// 在 `at` 处插入了 `n` 字节的文本：之后的图片位置整体右移。
    ///
    /// 行内图片在模型里只是一个 `U+FFFC` 字符，位置不会自己跟着文本走，
    /// 少了这一步「在图片前面打字」就会让图片的字节位置失效、序列化时退化成裸字符。
    pub fn shift_images_after_insert(&mut self, at: usize, n: usize) {
        if self.images.is_empty() || n == 0 {
            return;
        }
        for im in &mut self.images {
            if im.pos >= at {
                im.pos += n;
            }
        }
    }

    /// 删除了 `from..to`：落在区间里的图片一起删掉，之后的图片左移。
    pub fn shift_images_after_remove(&mut self, from: usize, to: usize) {
        if self.images.is_empty() || to <= from {
            return;
        }
        self.images.retain(|im| !(im.pos >= from && im.pos < to));
        for im in &mut self.images {
            if im.pos >= to {
                im.pos -= to - from;
            }
        }
    }

    /// 插入文本时行内公式表跟着挪（和图片同一套规则：就是个占位字符）
    pub fn shift_math_after_insert(&mut self, at: usize, n: usize) {
        if self.inline_math.is_empty() || n == 0 {
            return;
        }
        for (pos, _) in &mut self.inline_math {
            if *pos >= at {
                *pos += n;
            }
        }
    }

    /// 删除区间时：落在区间里的公式一并丢掉，后面的左移。
    pub fn shift_math_after_remove(&mut self, from: usize, to: usize) {
        if self.inline_math.is_empty() || to <= from {
            return;
        }
        self.inline_math
            .retain(|(pos, _)| !(*pos >= from && *pos < to));
        for (pos, _) in &mut self.inline_math {
            if *pos >= to {
                *pos -= to - from;
            }
        }
    }

    /// 插入文本时的链接区间维护：插在链接前面整体右移，插在链接内部则把链接撑长。
    pub fn shift_links_after_insert(&mut self, at: usize, n: usize) {
        if self.links.is_empty() || n == 0 {
            return;
        }
        for l in &mut self.links {
            if at <= l.start {
                l.start += n;
                l.end += n;
            } else if at < l.end {
                l.end += n;
            }
        }
    }

    /// 删除区间时的链接区间维护：整体删掉的链接丢弃，被切到的收缩或截断。
    pub fn shift_links_after_remove(&mut self, from: usize, to: usize) {
        if self.links.is_empty() || to <= from {
            return;
        }
        let d = to - from;
        for l in &mut self.links {
            if l.end <= from {
                continue;
            }
            if l.start >= to {
                l.start -= d;
                l.end -= d;
                continue;
            }
            // 有交集：把被删掉的部分从区间里扣掉
            let new_start = if l.start >= from { from } else { l.start };
            let new_end = if l.end >= to { l.end - d } else { from };
            l.start = new_start;
            l.end = new_end;
        }
        self.links.retain(|l| l.end > l.start);
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// 空段落可与相邻段落合并（代码块的空行不算）。
    pub fn is_mergeable(&self) -> bool {
        self.text.is_empty()
            && !matches!(
                self.kind,
                BlockKind::CodeFence(_) | BlockKind::ThematicBreak | BlockKind::Image
            )
    }

    pub fn style_at(&self, byte: usize) -> Style {
        let mut acc = 0usize;
        for r in &self.runs {
            if byte < acc + r.len {
                return r.style;
            }
            acc += r.len;
        }
        Style::PLAIN
    }

    /// 把 runs 修剪到 `[start, end)` 区间（用于切分一个段落）。
    pub fn slice_runs(&self, start: usize, end: usize) -> Vec<Run> {
        let mut out = Vec::new();
        let mut acc = 0usize;
        for r in &self.runs {
            let r_start = acc;
            let r_end = acc + r.len;
            acc = r_end;
            if r_end <= start || r_start >= end {
                continue;
            }
            let s = start.max(r_start);
            let e = end.min(r_end);
            if e > s {
                out.push(Run {
                    len: e - s,
                    style: r.style,
                });
            }
        }
        out
    }

    /// 在 `at` 处按样式切分（插入文本时用）。
    pub fn insert_run_at(&mut self, at: usize, style: Style, len: usize) {
        if len == 0 {
            return;
        }
        let mut new_runs = Vec::with_capacity(self.runs.len() + 1);
        let mut acc = 0usize;
        let mut inserted = false;
        for r in &self.runs {
            let r_start = acc;
            let r_end = acc + r.len;
            if !inserted && at <= r_start {
                new_runs.push(Run { len, style });
                inserted = true;
            }
            if at > r_start && at < r_end {
                let left = at - r_start;
                new_runs.push(Run {
                    len: left,
                    style: r.style,
                });
                new_runs.push(Run { len, style });
                inserted = true;
                new_runs.push(Run {
                    len: r.len - left,
                    style: r.style,
                });
            } else {
                new_runs.push(r.clone());
            }
            acc = r_end;
        }
        if !inserted {
            new_runs.push(Run { len, style });
        }
        self.runs = new_runs;
        self.normalize_runs();
    }

    /// 合并相邻同样式区间、裁剪越界、补齐空洞。
    pub fn normalize_runs(&mut self) {
        let total = self.text.len();
        if total == 0 {
            self.runs.clear();
            return;
        }
        let mut out: Vec<Run> = Vec::with_capacity(self.runs.len() + 1);
        let mut acc = 0usize;
        for r in &self.runs {
            if r.len == 0 || acc >= total {
                continue;
            }
            let len = r.len.min(total - acc);
            match out.last_mut() {
                Some(last) if last.style == r.style => last.len += len,
                _ => out.push(Run {
                    len,
                    style: r.style,
                }),
            }
            acc += len;
        }
        if acc < total {
            let style = out.last().map(|r| r.style).unwrap_or(Style::PLAIN);
            match out.last_mut() {
                Some(last) if last.style == style => last.len += total - acc,
                _ => out.push(Run {
                    len: total - acc,
                    style,
                }),
            }
        }
        self.runs = out;
    }
}

#[derive(Clone, Debug, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    pub(crate) next_id: u64,
}

impl Document {
    pub fn new() -> Self {
        let mut d = Document {
            blocks: Vec::new(),
            next_id: 0,
        };
        let id = d.alloc_id();
        d.blocks.push(Block::new(id, BlockKind::Paragraph, ""));
        d
    }

    pub fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// 用一整份块树直接建文档（解析缓存命中时走这里）：
    /// `next_id` 接到最大 id 之后，新建块不会和旧块撞号。
    pub fn from_blocks(blocks: Vec<Block>) -> Self {
        let next_id = blocks.iter().map(|b| b.id).max().unwrap_or(0);
        let mut d = Document { blocks, next_id };
        if d.blocks.is_empty() {
            let id = d.alloc_id();
            d.blocks.push(Block::new(id, BlockKind::Paragraph, ""));
        }
        d
    }

    /// 由外部（如文件加载）给定 id 的块直接推入。
    pub fn push(&mut self, kind: BlockKind, text: impl Into<String>) -> usize {
        let id = self.alloc_id();
        self.blocks.push(Block::new(id, kind, text));
        self.blocks.len() - 1
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.blocks.iter().position(|b| b.id == id)
    }
}
