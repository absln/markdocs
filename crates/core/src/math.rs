//! 数学公式：一个「够用」的 LaTeX 子集，加一层自己的排版盒子。
//!
//! 为什么不引第三方渲染器：`$...$` 要走 `latex → SVG → 光栅化` 那条路就需要
//! SVG 解析 + 光栅化两套依赖，而且渲染结果是位图——字号一改就得全部重来，
//! 和这套「字号是全局变量、改一下就重排」的架构正好拧着。
//!
//! 这里换一条路：把公式解析成表达式树，再按 TeX 的盒子模型自己算位置——
//! 每个字形一个 `(x, y, 字号)`，分数线/根号横线是矩形。结果全是矢量的，
//! 跟着字号缩放、跟着主题变色，和正文共用同一套度量。
//!
//! 坐标系：**盒子基线是 y = 0，向上为负**（和屏幕一致），
//! `asc` 是基线以上高度、`desc` 是基线以下深度，两者都用正数表示。

use crate::layout::Metrics;
use crate::model::Style;

/// 解析出来的公式表达式
#[derive(Debug, Clone, PartialEq)]
pub enum MExpr {
    /// 一串并列的原子
    Row(Vec<MExpr>),
    /// 一个字形（多字符的是函数名，如 `sin`）
    Sym {
        text: String,
        /// 拉丁字母走斜体（数学惯例：变量斜、函数名正）
        italic: bool,
    },
    /// 分式
    Frac(Box<MExpr>, Box<MExpr>),
    /// 根号：`.0` 是次数（`\sqrt[3]{x}` 的 3），`.1` 是被开方的内容
    Sqrt(Option<Box<MExpr>>, Box<MExpr>),
    /// 上下标
    Script {
        base: Box<MExpr>,
        sup: Option<Box<MExpr>>,
        sub: Option<Box<MExpr>>,
    },
    /// 大运算符：`\sum` / `\int` 这类，上下限摆在正上下方
    Big {
        text: String,
        sub: Option<Box<MExpr>>,
        sup: Option<Box<MExpr>>,
    },
    /// `\text{...}`：正体文字
    Text(String),
    /// 水平间距（em）
    Space(f32),
    /// 重音：`\hat{x}` 这类，标记画在内容正上方（`\underline` 在下方）
    Accent { mark: AccentMark, body: Box<MExpr> },
    /// `\left( … \right)`：括号高度跟着内容长，`None` 是 `\left.` 那种不画的
    Delim {
        open: Option<char>,
        close: Option<char>,
        body: Box<MExpr>,
    },
    /// 多行环境（`aligned` / `cases` / 矩阵）：每行按 `&` 拆成若干列，逐列对齐
    Aligned(Vec<Vec<MExpr>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccentMark {
    Hat,
    Bar,
    Tilde,
    Vec,
    Dot,
    Ddot,
    Underline,
}

// ---------- 解析 ----------

struct P {
    cs: Vec<char>,
    i: usize,
    /// 正处在第几层 `\left … \right` 里：`row` 靠它知道该在 `\right` 处收手
    in_left: usize,
}

/// 解析一段公式源码。语法错误尽量不失败：认不出的命令按字面输出，
/// 缺参数的 `\frac` 用空盒子顶上——**宁可难看，也不能把用户写的字吃掉**。
pub fn parse(src: &str) -> MExpr {
    let mut p = P {
        cs: src.chars().collect(),
        i: 0,
        in_left: 0,
    };
    p.row(false)
}

impl P {
    fn peek(&self) -> Option<char> {
        self.cs.get(self.i).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek();
        if c.is_some() {
            self.i += 1;
        }
        c
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c == ' ' || c == '\t' || c == '\n' || c == '\r') {
            self.i += 1;
        }
    }

    /// 读到 `}` 或结尾为止
    fn row(&mut self, in_group: bool) -> MExpr {
        let mut out: Vec<MExpr> = Vec::new();
        loop {
            self.skip_ws();
            // `\left … \right` 的中间部分读到 `\right` 为止（它自己由 `\left` 分支吃）
            if self.in_left > 0 && self.at_named("right") {
                break;
            }
            match self.peek() {
                None => break,
                Some('}') if in_group => {
                    self.bump();
                    break;
                }
                Some('}') => {
                    // 落单的 `}`：当字面量画出来，别吞
                    self.bump();
                    out.push(MExpr::Sym {
                        text: "}".into(),
                        italic: false,
                    });
                }
                _ => {
                    if let Some(n) = self.atom() {
                        out.push(n);
                    }
                }
            }
        }
        if out.len() == 1 {
            out.pop().unwrap()
        } else {
            MExpr::Row(out)
        }
    }

    /// 一个参数：`{...}` 或者单个原子（**不带**上下标——
    /// `x_i^2` 里的 `i` 不能被 `^2` 吃掉，那整个上下标会变成对方的嵌套）
    fn arg(&mut self) -> MExpr {
        self.skip_ws();
        if self.peek() == Some('{') {
            self.bump();
            self.row(true)
        } else {
            match self.naked() {
                Some(n) => n,
                None => MExpr::Row(Vec::new()),
            }
        }
    }

    /// 原子 + 后缀上下标
    fn atom(&mut self) -> Option<MExpr> {
        let mut base = self.naked()?;
        let mut sup: Option<MExpr> = None;
        let mut sub: Option<MExpr> = None;
        loop {
            self.skip_ws();
            match self.peek() {
                Some('^') => {
                    self.bump();
                    sup = Some(self.arg());
                }
                Some('_') => {
                    self.bump();
                    sub = Some(self.arg());
                }
                _ => break,
            }
        }
        if sup.is_some() || sub.is_some() {
            // 大运算符的上下限要摆在正上下方，不能当成普通上标
            if let MExpr::Big { text, .. } = &base {
                base = MExpr::Big {
                    text: text.clone(),
                    sub: sub.map(Box::new),
                    sup: sup.map(Box::new),
                };
            } else {
                base = MExpr::Script {
                    base: Box::new(base),
                    sup: sup.map(Box::new),
                    sub: sub.map(Box::new),
                };
            }
        }
        Some(base)
    }

    /// 不带后缀的原子
    fn naked(&mut self) -> Option<MExpr> {
        self.skip_ws();
        Some(match self.bump()? {
            '{' => self.row(true),
            '^' | '_' => {
                // 前面没有底数的上下标：底数当空串，照样画出来
                self.i -= 1;
                MExpr::Row(Vec::new())
            }
            '\\' => self.command(),
            '$' => return self.naked(), // `$` 由外层剥掉了，剩下的一律当分隔符
            c => sym_of_char(c),
        })
    }

    /// 当前位置是不是 `\name`（且后面不再是字母，免得 `\right` 吃掉 `\rightarrow`）
    fn at_named(&self, name: &str) -> bool {
        if self.peek() != Some('\\') {
            return false;
        }
        let mut j = self.i + 1;
        for want in name.chars() {
            if self.cs.get(j) != Some(&want) {
                return false;
            }
            j += 1;
        }
        !self.cs.get(j).map(|c| c.is_alphabetic()).unwrap_or(false)
    }

    /// `\left` / `\right` 后面那个定界符；`.` 表示这一侧不画
    fn delim(&mut self) -> Option<char> {
        self.skip_ws();
        match self.peek() {
            Some('\\') => {
                self.bump();
                self.bump()
            }
            Some('.') => {
                self.bump();
                None
            }
            Some(c) => {
                self.bump();
                Some(c)
            }
            None => None,
        }
    }

    /// 读一个 `{...}` 里的原文（环境名用）
    fn braces(&mut self) -> String {
        self.skip_ws();
        if self.peek() != Some('{') {
            return String::new();
        }
        self.bump();
        let mut s = String::new();
        let mut depth = 1;
        while let Some(c) = self.bump() {
            match c {
                '{' => {
                    depth += 1;
                    s.push(c);
                }
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    s.push(c);
                }
                _ => s.push(c),
            }
        }
        s
    }

    /// 从当前位置一直读到配对的 `\end{env}`，返回中间的原文
    fn env_body(&mut self, env: &str) -> String {
        let mut out = String::new();
        let mut depth = 1usize;
        while self.peek().is_some() {
            if self.peek() == Some('\\') {
                self.bump();
                let mut name = String::new();
                while let Some(c) = self.peek() {
                    if c.is_alphabetic() {
                        name.push(c);
                        self.i += 1;
                    } else {
                        break;
                    }
                }
                if name.is_empty() {
                    // 单字符命令（`\\`、`\,`）：原样保留
                    out.push('\\');
                    if let Some(c) = self.bump() {
                        out.push(c);
                    }
                    continue;
                }
                if name == "begin" || name == "end" {
                    let arg = self.braces();
                    if name == "begin" {
                        depth += 1;
                    } else {
                        depth -= 1;
                    }
                    if depth == 0 && name == "end" && arg == env {
                        return out;
                    }
                    out.push('\\');
                    out.push_str(&name);
                    out.push('{');
                    out.push_str(&arg);
                    out.push('}');
                    continue;
                }
                out.push('\\');
                out.push_str(&name);
                continue;
            }
            out.push(self.bump().unwrap());
        }
        out
    }

    /// 一个 `\begin{…}…\end{…}` 环境：按行、按 `&` 拆开再逐段递归解析
    fn environment(&mut self) -> MExpr {
        let env = self.braces();
        let body = self.env_body(&env);
        let mut rows: Vec<Vec<MExpr>> = Vec::new();
        for line in body.split("\\\\") {
            let mut line = line.trim();
            // `\\[1ex]` 这种行距参数直接跳过
            if let Some(rest) = line.strip_prefix('[') {
                line = rest.split_once(']').map(|x| x.1).unwrap_or("").trim();
            }
            if line.is_empty() {
                continue;
            }
            rows.push(line.split('&').map(parse).collect());
        }
        let aligned = MExpr::Aligned(rows);
        match env.as_str() {
            "cases" | "dcases" => MExpr::Delim {
                open: Some('{'),
                close: None,
                body: Box::new(aligned),
            },
            "pmatrix" => MExpr::Delim {
                open: Some('('),
                close: Some(')'),
                body: Box::new(aligned),
            },
            "bmatrix" => MExpr::Delim {
                open: Some('['),
                close: Some(']'),
                body: Box::new(aligned),
            },
            "Bmatrix" => MExpr::Delim {
                open: Some('{'),
                close: Some('}'),
                body: Box::new(aligned),
            },
            "vmatrix" => MExpr::Delim {
                open: Some('|'),
                close: Some('|'),
                body: Box::new(aligned),
            },
            _ => aligned,
        }
    }

    fn command(&mut self) -> MExpr {
        // `\,` `\;` `\ ` 这类单字符命令
        if let Some(c) = self.peek() {
            if !c.is_alphabetic() {
                self.bump();
                return match c {
                    ',' => MExpr::Space(0.167),
                    ';' => MExpr::Space(0.278),
                    ':' => MExpr::Space(0.222),
                    '!' => MExpr::Space(-0.167),
                    ' ' => MExpr::Space(0.25),
                    '\\' => MExpr::Row(Vec::new()),
                    _ => MExpr::Sym {
                        text: c.to_string(),
                        italic: false,
                    },
                };
            }
        }
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if c.is_alphabetic() {
                name.push(c);
                self.i += 1;
            } else {
                break;
            }
        }
        match name.as_str() {
            "frac" | "dfrac" | "tfrac" => {
                let a = self.arg();
                let b = self.arg();
                MExpr::Frac(Box::new(a), Box::new(b))
            }
            // 下标堆叠：`\substack{a \\ b}` 是「一列多行」，渲染按 Aligned 的单列走，
            // 只是字号随上下标缩小（缩小在排版侧按上下文处理）
            "substack" => {
                self.skip_ws();
                let body = self.braces();
                let rows: Vec<Vec<MExpr>> = body
                    .split("\\\\")
                    .map(|l| l.trim())
                    .filter(|l| !l.is_empty())
                    .map(|l| vec![parse(l)])
                    .collect();
                MExpr::Aligned(rows)
            }
            "sqrt" => {
                self.skip_ws();
                let mut deg = None;
                if self.peek() == Some('[') {
                    self.bump();
                    let mut d = Vec::new();
                    while let Some(c) = self.peek() {
                        if c == ']' {
                            self.bump();
                            break;
                        }
                        d.push(c);
                        self.i += 1;
                    }
                    deg = Some(Box::new(MExpr::Text(d.into_iter().collect())));
                }
                let body = self.arg();
                MExpr::Sqrt(deg, Box::new(body))
            }
            "text" | "mathrm" | "operatorname" => {
                self.skip_ws();
                let mut s = String::new();
                if self.peek() == Some('{') {
                    self.bump();
                    let mut depth = 1;
                    while let Some(c) = self.bump() {
                        if c == '{' {
                            depth += 1;
                        } else if c == '}' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        s.push(c);
                    }
                }
                MExpr::Text(s)
            }
            "sum" | "prod" | "int" | "iint" | "oint" | "lim" | "bigcup" | "bigcap" => {
                let glyph = match name.as_str() {
                    "sum" => "∑",
                    "prod" => "∏",
                    "int" => "∫",
                    "iint" => "∬",
                    "oint" => "∮",
                    "lim" => "lim",
                    "bigcup" => "⋃",
                    _ => "⋂",
                };
                MExpr::Big {
                    text: glyph.to_string(),
                    sub: None,
                    sup: None,
                }
            }
            "quad" => MExpr::Space(1.0),
            "qquad" => MExpr::Space(2.0),
            // 重音：标记与内容分开摆，高度由内容决定
            "hat" | "widehat" => MExpr::Accent {
                mark: AccentMark::Hat,
                body: Box::new(self.arg()),
            },
            "bar" | "overline" => MExpr::Accent {
                mark: AccentMark::Bar,
                body: Box::new(self.arg()),
            },
            "tilde" | "widetilde" => MExpr::Accent {
                mark: AccentMark::Tilde,
                body: Box::new(self.arg()),
            },
            "vec" | "overrightarrow" => MExpr::Accent {
                mark: AccentMark::Vec,
                body: Box::new(self.arg()),
            },
            "dot" => MExpr::Accent {
                mark: AccentMark::Dot,
                body: Box::new(self.arg()),
            },
            "ddot" => MExpr::Accent {
                mark: AccentMark::Ddot,
                body: Box::new(self.arg()),
            },
            "underline" => MExpr::Accent {
                mark: AccentMark::Underline,
                body: Box::new(self.arg()),
            },
            "left" => {
                let open = self.delim();
                self.in_left += 1;
                let body = self.row(false);
                self.in_left -= 1;
                let close = if self.at_named("right") {
                    self.i += 1 + "right".chars().count();
                    self.delim()
                } else {
                    None
                };
                MExpr::Delim {
                    open,
                    close,
                    body: Box::new(body),
                }
            }
            "begin" => self.environment(),
            "right" => {
                // 落单的 `\right`（没配 `\left`）：当普通字符画出来
                self.skip_ws();
                match self.bump() {
                    Some('.') => MExpr::Row(Vec::new()),
                    Some(c) => sym_of_char(c),
                    None => MExpr::Row(Vec::new()),
                }
            }
            // 函数名：正体，前面带一个细间距
            "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "log" | "ln" | "lg" | "exp" | "max"
            | "min" | "sup" | "inf" | "det" | "gcd" | "mod" => {
                MExpr::Row(vec![MExpr::Text(name), MExpr::Space(0.08)])
            }
            _ => {
                if let Some(c) = greek(&name) {
                    MExpr::Sym {
                        text: c.to_string(),
                        italic: name
                            .chars()
                            .next()
                            .map(|c| c.is_lowercase())
                            .unwrap_or(false),
                    }
                } else if let Some(c) = symbol(&name) {
                    MExpr::Sym {
                        text: c.to_string(),
                        italic: false,
                    }
                } else {
                    // 认不出的命令：按字面画出来，别凭空消失
                    MExpr::Text(name)
                }
            }
        }
    }
}

fn sym_of_char(c: char) -> MExpr {
    if c.is_ascii_alphabetic() {
        MExpr::Sym {
            text: c.to_string(),
            italic: true,
        }
    } else if c == '-' {
        MExpr::Sym {
            text: "−".into(),
            italic: false,
        }
    } else {
        MExpr::Sym {
            text: c.to_string(),
            italic: false,
        }
    }
}

fn greek(name: &str) -> Option<char> {
    Some(match name {
        "alpha" => 'α',
        "beta" => 'β',
        "gamma" => 'γ',
        "delta" => 'δ',
        "epsilon" => 'ε',
        "varepsilon" => 'ε',
        "zeta" => 'ζ',
        "eta" => 'η',
        "theta" => 'θ',
        "iota" => 'ι',
        "kappa" => 'κ',
        "lambda" => 'λ',
        "mu" => 'μ',
        "nu" => 'ν',
        "xi" => 'ξ',
        "pi" => 'π',
        "rho" => 'ρ',
        "sigma" => 'σ',
        "tau" => 'τ',
        "upsilon" => 'υ',
        "phi" => 'φ',
        "chi" => 'χ',
        "psi" => 'ψ',
        "omega" => 'ω',
        "Gamma" => 'Γ',
        "Delta" => 'Δ',
        "Theta" => 'Θ',
        "Lambda" => 'Λ',
        "Xi" => 'Ξ',
        "Pi" => 'Π',
        "Sigma" => 'Σ',
        "Upsilon" => 'Υ',
        "Phi" => 'Φ',
        "Psi" => 'Ψ',
        "Omega" => 'Ω',
        _ => return None,
    })
}

fn symbol(name: &str) -> Option<char> {
    Some(match name {
        "cdot" => '·',
        "times" => '×',
        "div" => '÷',
        "pm" => '±',
        "mp" => '∓',
        "le" | "leq" => '≤',
        "ge" | "geq" => '≥',
        "ne" | "neq" => '≠',
        "approx" => '≈',
        "equiv" => '≡',
        "sim" => '∼',
        "propto" => '∝',
        "infty" => '∞',
        "partial" => '∂',
        "nabla" => '∇',
        "to" | "rightarrow" => '→',
        "leftarrow" => '←',
        "Rightarrow" => '⇒',
        "leftrightarrow" => '↔',
        "in" => '∈',
        "notin" => '∉',
        "subset" => '⊂',
        "supset" => '⊃',
        "cup" => '∪',
        "cap" => '∩',
        "forall" => '∀',
        "exists" => '∃',
        "cdots" => '⋯',
        "ldots" | "dots" => '…',
        "prime" => '′',
        "angle" => '∠',
        "degree" => '°',
        _ => return None,
    })
}

// ---------- 排版 ----------

/// 一个绘制项：字形，或者一条线（分数线 / 根号横线）
#[derive(Debug, Clone, PartialEq)]
pub struct MItem {
    /// 相对盒子左边
    pub x: f32,
    /// 相对盒子基线（向上为负）；这是绘制项的**上沿**
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// 上沿到基线的距离。字形用它把自己摆正（真实字体 ascent 往往不等于这个值，
    /// 视图层要拿它换算绘制原点）；规则线的这个值就是 `h`
    pub asc: f32,
    pub glyph: Option<Glyph>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub text: String,
    pub size: f32,
    pub italic: bool,
}

/// 排版结果：一堆绘制项 + 盒子的三条基准线
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MBox {
    pub w: f32,
    pub asc: f32,
    pub desc: f32,
    pub items: Vec<MItem>,
}

impl MBox {
    fn shift(&mut self, dx: f32, dy: f32) {
        for it in &mut self.items {
            it.x += dx;
            it.y += dy;
        }
    }

    /// 横向拼接：`b` 排到 `a` 右边，基线对齐
    fn cat(mut a: MBox, b: MBox) -> MBox {
        let dx = a.w;
        let mut b = b;
        b.shift(dx, 0.0);
        a.items.extend(b.items);
        a.w = dx + b.w;
        a.asc = a.asc.max(b.asc);
        a.desc = a.desc.max(b.desc);
        a
    }
}

struct Ctx<'a> {
    metrics: &'a Metrics,
}

impl<'a> Ctx<'a> {
    fn scale(&self, size: f32) -> f32 {
        size / self.metrics.font_size.max(1.0)
    }

    fn text_w(&self, s: &str, size: f32, style: Style) -> f32 {
        s.chars()
            .map(|c| self.metrics.char_width(c, style, self.scale(size)))
            .sum()
    }

    fn glyph(&self, text: &str, size: f32, italic: bool) -> MBox {
        let style = if italic {
            Style {
                italic: true,
                ..Style::PLAIN
            }
        } else {
            Style::PLAIN
        };
        let w = self.text_w(text, size, style);
        // 括号、绝对值这类「高个子」字符上下都要留够，否则一抬高就被切
        let (asc, desc) = match text {
            "(" | ")" | "[" | "]" | "{" | "}" | "|" | "√" => (0.86 * size, 0.26 * size),
            "∫" | "∬" | "∮" => (0.95 * size, 0.35 * size),
            // 求和号这类：字体里的墨迹比按字符估出来的宽得多、也高得多，
            // 估窄了上下限会溢到符号两侧
            "∑" | "∏" | "⋃" | "⋂" => (0.88 * size, 0.16 * size),
            _ => (0.72 * size, 0.2 * size),
        };
        let w = match text {
            "∑" | "∏" | "⋃" | "⋂" => w.max(1.02 * size),
            "∫" | "∬" | "∮" => w.max(0.55 * size),
            _ => w,
        };
        MBox {
            w,
            asc,
            desc,
            items: vec![MItem {
                x: 0.0,
                y: 0.0,
                w,
                h: asc + desc,
                asc,
                glyph: Some(Glyph {
                    text: text.to_string(),
                    size,
                    italic,
                }),
            }],
        }
    }
}

/// 纯横向留白
fn space_box(w: f32) -> MBox {
    MBox {
        w,
        asc: 0.0,
        desc: 0.0,
        items: Vec::new(),
    }
}

/// 排版：给定表达式与字号，算出盒子和绘制项
pub fn layout(expr: &MExpr, metrics: &Metrics, size: f32) -> MBox {
    let ctx = Ctx { metrics };
    layout_inner(expr, &ctx, size)
}

fn layout_inner(e: &MExpr, ctx: &Ctx, size: f32) -> MBox {
    let script = size * 0.66;
    match e {
        MExpr::Row(items) => {
            let mut acc: Option<MBox> = None;
            for it in items {
                // 关系符 / 二元运算符两侧留气口，否则 `E=mc^2` 挤成一坨
                let side = match it {
                    MExpr::Sym { text, .. } => match text.as_str() {
                        "=" | "<" | ">" | "≤" | "≥" | "≠" | "≈" | "≡" | "→" | "←" | "⇒" | "⇔"
                        | "∈" | "⊂" | "⊆" => 0.26,
                        "+" | "−" | "-" | "±" | "∓" | "×" | "÷" | "·" | "⋅" => 0.18,
                        _ => 0.0,
                    },
                    _ => 0.0,
                };
                let mut b = layout_inner(it, ctx, size);
                if side > 0.0 {
                    b = MBox::cat(space_box(side * size), b);
                    b = MBox::cat(b, space_box(side * size));
                }
                acc = Some(match acc {
                    Some(a) => MBox::cat(a, b),
                    None => b,
                });
            }
            acc.unwrap_or_default()
        }
        MExpr::Sym { text, italic } => ctx.glyph(text, size, *italic),
        MExpr::Accent { mark, body } => {
            let mut b = layout_inner(body, ctx, size);
            let gap = 0.06 * size;
            match mark {
                // 横线类标记直接画线：宽度跟着内容走，长短不一才像手写公式
                AccentMark::Bar | AccentMark::Underline => {
                    let t = (size * 0.055).max(1.0);
                    let pad = 0.04 * size;
                    if *mark == AccentMark::Bar {
                        let y = -(b.asc + gap + t);
                        b.asc = b.asc.max(-y);
                        b.items.push(MItem {
                            x: pad,
                            y,
                            w: (b.w - 2.0 * pad).max(1.0),
                            h: t,
                            asc: t,
                            glyph: None,
                        });
                    } else {
                        let y = b.desc + gap;
                        b.desc = b.desc.max(y + t);
                        b.items.push(MItem {
                            x: pad,
                            y,
                            w: (b.w - 2.0 * pad).max(1.0),
                            h: t,
                            asc: t,
                            glyph: None,
                        });
                    }
                }
                _ => {
                    let (ch, k) = match mark {
                        AccentMark::Hat => ("ˆ", 0.95),
                        AccentMark::Tilde => ("˜", 0.95),
                        AccentMark::Vec => ("→", 0.62),
                        AccentMark::Ddot => ("¨", 0.8),
                        _ => ("˙", 0.8),
                    };
                    let mut m = ctx.glyph(ch, size * k, false);
                    let dx = (b.w - m.w) / 2.0;
                    let y = -(b.asc + gap + m.desc);
                    m.shift(dx, y);
                    b.asc = b.asc.max(-y + m.asc);
                    b.items.extend(m.items);
                }
            }
            b
        }

        MExpr::Delim { open, close, body } => {
            let b = layout_inner(body, ctx, size);
            let pad = 0.06 * size;
            let gap = 0.06 * size;
            let h = b.asc + b.desc + pad * 2.0;
            // 括号按内容总高折算字号（字形可见高度约 1.12em），低于正常字号就不缩
            let gsize = (h / 1.12).max(size);
            let top = -(b.asc + pad);
            let mut out = MBox::default();
            let mut x = 0.0;
            if let Some(c) = open {
                let mut g = ctx.glyph(&c.to_string(), gsize, false);
                x = g.w + gap;
                g.shift(0.0, top);
                out.items.extend(g.items);
            }
            let mut bb = b;
            bb.shift(x, 0.0);
            x += bb.w;
            out.items.extend(bb.items);
            if let Some(c) = close {
                let mut g = ctx.glyph(&c.to_string(), gsize, false);
                let gw = g.w;
                g.shift(x + gap, top);
                out.items.extend(g.items);
                x += gw + gap;
            }
            out.w = x;
            out.asc = -top;
            out.desc = top + h;
            out
        }
        MExpr::Aligned(rows) => {
            let gap = 0.5 * size;
            let line_gap = 0.4 * size;
            let laid: Vec<Vec<MBox>> = rows
                .iter()
                .map(|r| r.iter().map(|c| layout_inner(c, ctx, size)).collect())
                .collect();
            let ncols = laid.iter().map(|r| r.len()).max().unwrap_or(0);
            let mut col_w = vec![0.0f32; ncols];
            for r in &laid {
                for (j, c) in r.iter().enumerate() {
                    col_w[j] = col_w[j].max(c.w);
                }
            }
            let mut out = MBox {
                w: col_w.iter().sum::<f32>() + gap * ncols.saturating_sub(1) as f32,
                ..MBox::default()
            };
            let mut baseline = 0.0f32;
            let mut prev_desc = 0.0f32;
            for (ri, r) in laid.iter().enumerate() {
                let row_asc = r.iter().map(|c| c.asc).fold(0.0, f32::max);
                let row_desc = r.iter().map(|c| c.desc).fold(0.0, f32::max);
                if ri == 0 {
                    out.asc = row_asc;
                } else {
                    baseline += prev_desc + line_gap + row_asc;
                }
                let mut x = 0.0;
                for (j, c) in r.iter().enumerate() {
                    let mut c = c.clone();
                    c.shift(x, baseline);
                    out.items.extend(c.items);
                    x += col_w[j] + gap;
                }
                out.desc = baseline + row_desc;
                prev_desc = row_desc;
            }
            out
        }

        MExpr::Text(s) => ctx.glyph(s, size * 0.94, false),
        MExpr::Space(em) => MBox {
            w: em * size,
            asc: 0.0,
            desc: 0.0,
            items: Vec::new(),
        },
        MExpr::Frac(num, den) => {
            let n = layout_inner(num, ctx, size * 0.94);
            let d = layout_inner(den, ctx, size * 0.94);
            let pad = 0.14 * size;
            let t = (0.055 * size).max(1.0);
            let axis = 0.28 * size;
            let w = n.w.max(d.w) + pad * 2.0;
            let mut out = MBox {
                w,
                asc: 0.0,
                desc: 0.0,
                items: Vec::new(),
            };
            // 分数线压在数学轴上
            let bar_y = -axis;
            out.items.push(MItem {
                x: 0.0,
                y: bar_y - t * 0.5,
                w,
                h: t,
                asc: t,
                glyph: None,
            });
            let mut n = n;
            n.shift((w - n.w) * 0.5, bar_y - t * 0.5 - pad - n.desc);
            out.asc = (-n.asc).max(-bar_y + t * 0.5 + pad + n.asc).max(out.asc);
            out.asc = (bar_y - t * 0.5 - pad - n.asc).abs();
            out.desc = out.desc.max(-bar_y + t * 0.5 + pad + d.asc + d.desc);
            out.items.extend(n.items);
            let mut d = d;
            d.shift((w - d.w) * 0.5, bar_y + t * 0.5 + pad + d.asc);
            out.items.extend(d.items);
            out
        }
        MExpr::Sqrt(deg, body) => {
            let b = layout_inner(body, ctx, size);
            let pad = 0.12 * size;
            // 根号的字形要够高：按内容总高折算，缺这一条会看到「横线比符号高」
            let inner_h = b.asc + b.desc + pad * 2.0;
            let radical_h = inner_h / 0.72; // 字形本身约 0.72em 的可见高度
            let radical = ctx.glyph("√", radical_h.max(size), false);
            let mut out = MBox {
                w: 0.0,
                asc: 0.0,
                desc: 0.0,
                items: Vec::new(),
            };
            let mut radical = radical;
            // 字体里 √ 的墨迹顶不到 em 框顶，往下放一点才能和横线接上
            radical.shift(0.0, -(b.asc + pad) + radical_h * 0.16);
            out.w = radical.w;
            out.asc = b.asc + pad + 0.02 * size;
            out.desc = b.desc + pad * 0.5;
            out.items.extend(radical.items);
            // 横线：从根号肩膀（右半边）起，盖住整个被开方内容
            let t = (0.05 * size).max(1.0);
            let shoulder = radical.w * 0.55;
            out.items.push(MItem {
                x: shoulder,
                y: -(b.asc + pad),
                w: radical.w - shoulder + b.w + pad,
                h: t,
                asc: t,
                glyph: None,
            });
            let mut b = b;
            b.shift(radical.w + pad * 0.3, 0.0);
            out.w = radical.w + pad * 0.3 + b.w + pad * 0.4;
            out.items.extend(b.items);
            if let Some(d) = deg {
                let db = layout_inner(d, ctx, script * 0.8);
                let mut db = db;
                db.shift(-db.w * 0.2, -(b.asc + pad + db.desc + 0.1 * size));
                out.items.extend(db.items);
            }
            out
        }
        MExpr::Script { base, sup, sub } => {
            let b = layout_inner(base, ctx, size);
            let s = sup.as_ref().map(|e| layout_inner(e, ctx, script));
            let sb = sub.as_ref().map(|e| layout_inner(e, ctx, script));
            let base_w = b.w;
            let sup_w = s.as_ref().map(|x| x.w).unwrap_or(0.0);
            let sub_w = sb.as_ref().map(|x| x.w).unwrap_or(0.0);
            // 上下标同时挂在同一个基上时下标要往右让位，否则 x²₂ 的两个角标会叠成一坨
            let both = sup.is_some() && sub.is_some();
            let sup_dx = base_w + 0.04 * size;
            let sub_dx = if both { sup_dx + sup_w * 0.55 } else { sup_dx };
            let mut out = MBox {
                w: (sup_dx + sup_w).max(sub_dx + sub_w),
                asc: b.asc,
                desc: b.desc,
                items: Vec::new(),
            };
            out.items.extend(b.items);
            if let Some(mut s) = s {
                // 上标基线抬到大约 0.44 个字号，且不低于底数的顶部
                let up = (b.asc * 0.72).max(0.36 * size);
                s.shift(sup_dx, -up);
                out.asc = out.asc.max(up + s.asc);
                out.items.extend(s.items);
            }
            if let Some(mut sb) = sb {
                let down = (b.desc * 0.6).max(0.16 * size);
                sb.shift(sub_dx, down);
                out.desc = out.desc.max(down + sb.desc);
                out.items.extend(sb.items);
            }
            out
        }
        MExpr::Big { text, sub, sup } => {
            // 大运算符按 1.35 倍画，上下限摆在正上下方
            let op = ctx.glyph(text, size * 1.35, false);
            let s = sup.as_ref().map(|e| layout_inner(e, ctx, script * 0.92));
            let sb = sub.as_ref().map(|e| layout_inner(e, ctx, script * 0.92));
            let w =
                op.w.max(s.as_ref().map(|x| x.w).unwrap_or(0.0))
                    .max(sb.as_ref().map(|x| x.w).unwrap_or(0.0));
            let mut out = MBox {
                w,
                asc: op.asc,
                desc: op.desc,
                items: Vec::new(),
            };
            let mut op = op;
            op.shift((w - op.w) * 0.5, 0.0);
            out.items.extend(op.items);
            if let Some(mut s) = s {
                s.shift((w - s.w) * 0.5, -(op.asc + s.desc + 0.14 * size));
                out.asc = (-(op.asc + 0.14 * size) - s.asc).abs();
                out.items.extend(s.items);
            }
            if let Some(mut sb) = sb {
                sb.shift((w - sb.w) * 0.5, op.desc + sb.asc + 0.14 * size);
                out.desc = op.desc + 0.14 * size + sb.asc + sb.desc;
                out.items.extend(sb.items);
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Metrics {
        // 每个字符固定 10 宽，尺寸好算
        Metrics::default().with_measure(|_| 10.0)
    }

    #[test]
    fn accents_sit_above_or_below_the_body() {
        let m = Metrics::default();
        for src in [
            r"\hat{x}",
            r"\bar{x+y}",
            r"\vec{v}",
            r"\dot{a}",
            r"\ddot{a}",
        ] {
            let e = parse(src);
            let b = layout(&e, &m, 16.0);
            assert!(b.asc > 0.0 && b.items.len() >= 2, "{src}: {b:?}");
        }
        // 下划线往下长，上界不该被它撑高
        let b = layout(&parse(r"\underline{ab}"), &m, 16.0);
        assert!(b.desc > 0.0, "{b:?}");
    }

    #[test]
    fn parses_frac_and_scripts() {
        let e = parse(r"\frac{a}{b} + x_i^2");
        match &e {
            MExpr::Row(items) => {
                assert!(matches!(items[0], MExpr::Frac(_, _)));
                assert!(items.iter().any(|i| matches!(
                    i,
                    MExpr::Script {
                        sup: Some(_),
                        sub: Some(_),
                        ..
                    }
                )));
            }
            other => panic!("应当解析成 Row，实际 {other:?}"),
        }
    }

    #[test]
    fn frac_bar_sits_on_the_axis_and_box_is_wide_enough() {
        let e = parse(r"\frac{a+b}{c}");
        let b = layout(&e, &m(), 20.0);
        // 有一条横线（glyph 为 None）
        let rules: Vec<&MItem> = b.items.iter().filter(|i| i.glyph.is_none()).collect();
        assert_eq!(rules.len(), 1);
        // 分母比分子宽：分数线要盖住两者中更宽的那个
        assert!(b.w >= 3.0 * 10.0, "w={}", b.w);
        // 横线在基线上方（数学轴），且分母在基线下方
        assert!(rules[0].y < 0.0);
        assert!(b.desc > 0.0 && b.asc > 0.0);
    }

    #[test]
    fn sqrt_vinculum_covers_the_body() {
        let e = parse(r"\sqrt{x+1}");
        let b = layout(&e, &m(), 20.0);
        let rules: Vec<&MItem> = b.items.iter().filter(|i| i.glyph.is_none()).collect();
        assert_eq!(rules.len(), 1, "根号应当有一条横线");
        // 横线长度要盖住根号字形 + 内容
        assert!(rules[0].w > 3.0 * 10.0, "rule w={}", rules[0].w);
        assert!(b.asc > 0.0 && b.desc >= 0.0);
    }

    #[test]
    fn stacked_scripts_are_offset_horizontally() {
        // x²₂：上下标同时挂在一个基上时，下标要往右让位，不能与上标上下对齐成一坨
        let e = parse("x_2^2");
        let b = layout(&e, &m(), 20.0);
        let twos: Vec<_> = b
            .items
            .iter()
            .filter(|i| i.glyph.as_ref().map(|g| g.text == "2") == Some(true))
            .collect();
        assert_eq!(twos.len(), 2);
        let (sup, sub) = if twos[0].y < twos[1].y {
            (twos[0], twos[1])
        } else {
            (twos[1], twos[0])
        };
        assert!(
            sub.x > sup.x + 1.0,
            "下标应错位到上标右侧：{} vs {}",
            sub.x,
            sup.x
        );
    }

    #[test]
    fn superscript_sits_above_the_base() {
        let e = parse("x^2");
        let b = layout(&e, &m(), 20.0);
        let base = b
            .items
            .iter()
            .find(|i| i.glyph.as_ref().map(|g| g.text == "x") == Some(true))
            .unwrap();
        let sup = b
            .items
            .iter()
            .find(|i| i.glyph.as_ref().map(|g| g.text == "2") == Some(true))
            .unwrap();
        assert!(
            sup.y < base.y,
            "上标应当在底数上方：{} vs {}",
            sup.y,
            base.y
        );
        // 上标字号更小
        assert!(sup.glyph.as_ref().unwrap().size < base.glyph.as_ref().unwrap().size);
        assert!(sup.x > base.x);
    }

    #[test]
    fn big_operator_puts_limits_above_and_below() {
        let e = parse(r"\sum_{i=1}^{n} x_i");
        let b = layout(&e, &m(), 20.0);
        let op = b
            .items
            .iter()
            .find(|i| i.glyph.as_ref().map(|g| g.text == "∑") == Some(true));
        let op = op.expect("应当有求和号");
        // 上下限都在求和号的正上下方：y 一负一正，x 居中
        assert!(
            b.items
                .iter()
                .any(|i| i.y < op.y && (i.x - op.x).abs() < 40.0)
        );
        assert!(b.items.iter().any(|i| i.y > op.y));
    }

    #[test]
    fn unknown_command_is_rendered_not_swallowed() {
        let e = parse(r"\notarealcommand + 1");
        let b = layout(&e, &m(), 20.0);
        let texts: String = b
            .items
            .iter()
            .filter_map(|i| i.glyph.as_ref().map(|g| g.text.clone()))
            .collect();
        assert!(texts.contains("notarealcommand"), "实际：{texts}");
    }

    fn glyph_x(b: &MBox, t: &str) -> Vec<f32> {
        b.items
            .iter()
            .filter(|i| i.glyph.as_ref().map(|g| g.text.as_str()) == Some(t))
            .map(|i| i.x)
            .collect()
    }

    #[test]
    fn substack_stacks_one_column_of_rows() {
        let e = parse(r"x_{\substack{a \\ b}}");
        let b = layout(&e, &m(), 16.0);
        let ys: Vec<f32> = b
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i.glyph.as_ref().map(|g| g.text.as_str()),
                    Some("a") | Some("b")
                )
            })
            .map(|i| i.y)
            .collect();
        assert_eq!(ys.len(), 2, "两行的字形都要画：{ys:?}");
        assert!((ys[0] - ys[1]).abs() > 4.0, "两行要错开成上下：{ys:?}");
        // 堆叠在下标位置：两行都不该跟主字「x」挤在同一高度
        let x0 = b
            .items
            .iter()
            .find(|i| i.glyph.as_ref().is_some_and(|g| g.text == "x"))
            .map(|i| i.y)
            .unwrap_or(0.0);
        assert!(
            ys.iter().all(|y| *y > x0),
            "下标行要低于主字：{ys:?} vs {x0}"
        );
    }

    #[test]
    fn aligned_rows_line_up_on_the_ampersand() {
        let e = parse(r"\begin{aligned} x &= 1 \\ yy &= 2 \end{aligned}");
        let b = layout(&e, &m(), 16.0);
        let mut eq = glyph_x(&b, "=");
        assert_eq!(eq.len(), 2, "两行的等号都要画出来：{eq:?}");
        eq.sort_by(|a, c| a.partial_cmp(c).unwrap());
        assert!((eq[0] - eq[1]).abs() < 0.01, "等号要按列对齐：{eq:?}");
        // 第二行要落在第一行下面
        let ones = glyph_x(&b, "1");
        let twos = glyph_x(&b, "2");
        let one_y = b
            .items
            .iter()
            .find(|i| i.glyph.as_ref().map(|g| g.text.as_str()) == Some("1"))
            .unwrap()
            .y;
        let two_y = b
            .items
            .iter()
            .find(|i| i.glyph.as_ref().map(|g| g.text.as_str()) == Some("2"))
            .unwrap()
            .y;
        assert!(two_y > one_y + 8.0, "第二行应当更靠下：{one_y} vs {two_y}");
        assert!(!ones.is_empty() && !twos.is_empty());
    }

    #[test]
    fn left_right_parens_grow_with_the_content() {
        let b = layout(&parse(r"\left(\frac{a}{b}\right)"), &m(), 16.0);
        let size = b
            .items
            .iter()
            .filter_map(|i| i.glyph.as_ref())
            .filter(|g| g.text == "(")
            .map(|g| g.size)
            .next()
            .expect("应当画左括号");
        assert!(size > 16.0, "分式两侧的括号要放大到 {size}");
        // `\left.` 这一侧不画
        let c = layout(&parse(r"\left. x \right|"), &m(), 16.0);
        assert!(glyph_x(&c, "|").len() == 1, "只有右侧那条竖线");
    }

    #[test]
    fn cases_puts_a_single_brace_on_the_left() {
        let b = layout(
            &parse(r"\begin{cases} x & x>0 \\ -x & x\le 0 \end{cases}"),
            &m(),
            16.0,
        );
        assert_eq!(glyph_x(&b, "{").len(), 1, "cases 左边一个大括号");
        assert!(glyph_x(&b, "}").is_empty(), "右边不画括号");
    }
}
