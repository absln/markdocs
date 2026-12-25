//! 配色与字号：整套调色板 + 全局字号。
//!
//! 用全局而不是字段：字号要串进十几个绘制函数（行高、光标高、上下标、表格行高、大纲行高、
//! shape_line 的 px 等），逐个传参既吵又容易漏，最后表现为「改了字号一半是新的」。

use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) const FONT_SIZE: f32 = 17.0;

/// 当前正文字号。为什么用全局而不是字段：字号要串进十几个绘制函数
/// （行高、光标高、上下标、表格行高、大纲行高、shape_line 的 px…），
/// 一个个往下传参数既吵又容易漏一处，最后表现为「改了字号一半是新的」。
/// 和 `th()` 取色是同一套思路：渲染路径读全局，改动点只有 `set_fs` 一个。
pub(crate) static FONT_PX: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 字号的可调范围（再小看不清、再大版心放不下几个字）
pub(crate) const FONT_MIN: f32 = 12.0;
pub(crate) const FONT_MAX: f32 = 32.0;

pub(crate) fn fs() -> f32 {
    let bits = FONT_PX.load(Ordering::Relaxed);
    if bits == 0 {
        FONT_SIZE
    } else {
        f32::from_bits(bits)
    }
}

pub(crate) fn set_fs(size: f32) {
    FONT_PX.store(size.to_bits(), Ordering::Relaxed);
}

// ---------------------------------------------------------------- 行距 / 语法标记

/// 行距倍数的默认值（正文行高 = 字号 × 这个数）。可调范围见下：
/// 再紧中文上下贴字，再松一屏放不下几行。
pub(crate) const LINE_RATIO_DEFAULT: f32 = 1.75;
pub(crate) const LINE_RATIO_MIN: f32 = 1.3;
pub(crate) const LINE_RATIO_MAX: f32 = 2.4;

static LINE_RATIO_PX: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(crate) fn line_ratio() -> f32 {
    let bits = LINE_RATIO_PX.load(Ordering::Relaxed);
    if bits == 0 {
        LINE_RATIO_DEFAULT
    } else {
        f32::from_bits(bits)
    }
}

pub(crate) fn set_line_ratio(r: f32) {
    LINE_RATIO_PX.store(
        r.clamp(LINE_RATIO_MIN, LINE_RATIO_MAX).to_bits(),
        Ordering::Relaxed,
    );
}

/// 是否所有段落都显示 Markdown 标记（默认只显示光标所在那段）。
static MARKUP_ALWAYS: AtomicBool = AtomicBool::new(false);

pub(crate) fn markup_always() -> bool {
    MARKUP_ALWAYS.load(Ordering::Relaxed)
}

pub(crate) fn set_markup_always(v: bool) {
    MARKUP_ALWAYS.store(v, Ordering::Relaxed);
}

/// 整套配色。视图层每一处 `rgb(…)` 都从这里取，换主题只改这一张表。
///
/// 用 `u32` 而不是 `Rgba`：`Rgba` 不是 `const fn` 友好的，`u32` 还能直接喂给 `rgb()`。
#[derive(Clone, Copy)]
pub(crate) struct Theme {
    /// 页面底色
    pub(crate) page: u32,
    /// 正文
    pub(crate) text: u32,
    /// 幽灵标记（`**`、`## ` 那些）
    pub(crate) ghost: u32,
    /// 强调色：链接、光标、勾选框、当前选中大纲行
    pub(crate) accent: u32,
    /// `[[双链]]` 色：和外部 URL 的蓝区分开，表示「点进去是另一个笔记」
    pub(crate) wiki_link: u32,
    /// 代码块底色
    pub(crate) code_bg: u32,
    /// 代码块头部条（语言标签 + 折叠按钮）
    pub(crate) code_header: u32,
    /// 行内代码底色
    pub(crate) inline_code_bg: u32,
    /// 代码正文色
    pub(crate) code_text: u32,
    /// 代码词法着色
    pub(crate) tok_kw: u32,
    pub(crate) tok_str: u32,
    pub(crate) tok_comment: u32,
    pub(crate) tok_number: u32,
    pub(crate) tok_type: u32,
    /// 选区
    pub(crate) selection: u32,
    /// 查找：全部命中 / 当前命中
    pub(crate) hit: u32,
    pub(crate) hit_cur: u32,
    /// 已完成任务项的灰字、状态栏次要文字
    pub(crate) muted: u32,
    /// 未勾选框的边
    pub(crate) check_border: u32,
    /// 表格
    pub(crate) table_header_bg: u32,
    pub(crate) table_line: u32,
    pub(crate) table_line_soft: u32,
    /// 大纲侧栏
    pub(crate) outline_bg: u32,
    pub(crate) outline_text: u32,
    pub(crate) status_sep: u32,
    /// 未保存标记
    pub(crate) dirty: u32,
    /// 弹层的遮罩
    pub(crate) mask: u32,
    /// 彩色底上的前景（勾选的白勾）
    pub(crate) on_accent: u32,
    /// 强调色 hover
    pub(crate) accent_hover: u32,
    /// 危险操作（不保存）
    pub(crate) danger: u32,
    /// Mermaid 图的框线与箭头
    pub(crate) diagram_line: u32,
}

pub(crate) const LIGHT: Theme = Theme {
    page: 0xfaf9f7,
    text: 0x2b2b2b,
    ghost: 0xa8adb5,
    accent: 0x1a73e8,
    wiki_link: 0x7b4fd1,
    code_bg: 0xf2f1ee,
    code_header: 0xe8e6e1,
    inline_code_bg: 0xf0efe9,
    code_text: 0x24292f,
    tok_kw: 0x0b5394,
    tok_str: 0xa31515,
    tok_comment: 0x6a737d,
    tok_number: 0x098658,
    tok_type: 0x267f99,
    selection: 0x9ecbff80,
    hit: 0xffe58f80,
    hit_cur: 0xffb74d99,
    muted: 0x9aa0a6,
    check_border: 0xb9bec5,
    table_header_bg: 0xf4f3ef,
    table_line: 0xd8d5cd,
    table_line_soft: 0xebe9e3,
    outline_bg: 0xf6f5f2,
    outline_text: 0x4a4a4a,
    status_sep: 0xe8e6e1,
    dirty: 0xd9822b,
    mask: 0x00000033,
    on_accent: 0xffffff,
    accent_hover: 0x1667d0,
    danger: 0xb03060,
    diagram_line: 0x8a8a86,
};

pub(crate) const DARK: Theme = Theme {
    page: 0x1e1f22,
    text: 0xd8d8d6,
    ghost: 0x64696f,
    accent: 0x5aa9ff,
    wiki_link: 0xb18cff,
    code_bg: 0x25272b,
    code_header: 0x1e2023,
    inline_code_bg: 0x2e3135,
    code_text: 0xd3d3d1,
    tok_kw: 0x7aa6e0,
    tok_str: 0xd98a7a,
    tok_comment: 0x7a828b,
    tok_number: 0x8fc98a,
    tok_type: 0x6fb3c0,
    selection: 0x2f5f9e99,
    hit: 0x6a5a1a99,
    hit_cur: 0xc07f00b3,
    muted: 0x818890,
    check_border: 0x5c6166,
    table_header_bg: 0x2a2d31,
    table_line: 0x3d4249,
    table_line_soft: 0x2d3034,
    outline_bg: 0x232529,
    outline_text: 0xb9bec5,
    status_sep: 0x33373c,
    dirty: 0xe0a050,
    mask: 0x00000080,
    on_accent: 0x0f1114,
    accent_hover: 0x458fe0,
    danger: 0xe06a8a,
    diagram_line: 0x6b7076,
};

pub(crate) static DARK_MODE: AtomicBool = AtomicBool::new(false);

/// 主题偏好：跟随系统 / 明色 / 暗色。`DARK_MODE` 只是「现在实际画哪套配色」，
/// 这里记的是用户选的那一项——跟随系统时明暗由窗口外观每帧校准（见 `follow_system`）。
static THEME_MODE: std::sync::Mutex<ThemeMode> = std::sync::Mutex::new(ThemeMode::System);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    /// 存盘 / 命令行用的标识：`system` / `light` / `dark`
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    pub(crate) fn parse(s: &str) -> ThemeMode {
        match s {
            "light" => ThemeMode::Light,
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::System,
        }
    }

    /// 这一项钉死的明暗；跟随系统是 `None`
    fn pinned(self) -> Option<bool> {
        match self {
            ThemeMode::System => None,
            ThemeMode::Light => Some(false),
            ThemeMode::Dark => Some(true),
        }
    }
}

pub(crate) fn mode() -> ThemeMode {
    THEME_MODE.lock().map(|m| *m).unwrap_or_default()
}

/// 换主题偏好。明色/暗色立刻生效；跟随系统交给 `follow_system` 按窗口外观校准。
pub(crate) fn set_mode(m: ThemeMode) {
    if let Ok(mut g) = THEME_MODE.lock() {
        *g = m;
    }
    if let Some(dark) = m.pinned() {
        set_dark(dark);
    }
}

/// 跟随系统时按窗口外观校准明暗；不是「跟随系统」就什么都不做。
/// 每帧调一次，系统换主题能当场跟上（不必重启）。
pub(crate) fn follow_system(system_dark: bool) {
    if mode() == ThemeMode::System {
        set_dark(system_dark);
    }
}

/// 设成指定的明暗；真的变了才重算配色（`refresh` 会新泄漏一张表）。
fn set_dark(dark: bool) {
    if DARK_MODE.load(Ordering::Relaxed) != dark {
        DARK_MODE.store(dark, Ordering::Relaxed);
        refresh();
    }
}

/// 字段名 ↔ `Theme` 字段的映射：外置主题是「按 key 覆盖」，靠它把 JSON 里的名字落到结构体上。
///
/// 用一个宏生成而不是手写 30 多个 match 分支：漏一个字段就是「那个颜色改了没反应」，
/// 而这种 bug 只在外置主题里才现形，很难发现。
macro_rules! define_field_access {
    ($($f:ident),* $(,)?) => {
        /// 按名字取字段的可变引用；不认识的名字返回 `None`（调用方据此报错）。
        pub(crate) fn field_mut<'a>(t: &'a mut Theme, k: &str) -> Option<&'a mut u32> {
            Some(match k {
                $(stringify!($f) => &mut t.$f,)*
                _ => return None,
            })
        }

        /// 全部字段名，用于「示例主题」和错误提示。
        pub(crate) fn field_names() -> &'static [&'static str] {
            &[$(stringify!($f)),*]
        }
    };
}

define_field_access!(
    page,
    text,
    ghost,
    accent,
    wiki_link,
    code_bg,
    code_header,
    inline_code_bg,
    code_text,
    tok_kw,
    tok_str,
    tok_comment,
    tok_number,
    tok_type,
    selection,
    hit,
    hit_cur,
    muted,
    check_border,
    table_header_bg,
    table_line,
    table_line_soft,
    outline_bg,
    outline_text,
    status_sep,
    dirty,
    mask,
    on_accent,
    accent_hover,
    danger,
    diagram_line,
);

/// 这个名字是不是 `Theme` 的字段（外置主题校验用，不用真的构造一份表）。
pub(crate) fn field_mut_at(k: &str) -> Option<()> {
    field_names().contains(&k).then_some(())
}

/// 外置主题的覆盖项（字段名 + 颜色值）。空 = 全用内置色。
static OVERRIDES: std::sync::Mutex<Vec<(String, u32)>> = std::sync::Mutex::new(Vec::new());

/// 当前生效的那张表。切换主题时整体换一份（旧的那份故意不回收：
/// `th()` 到处在返回 `&'static`，泄漏 130 字节换掉一堆生命周期标注，划算）。
static CURRENT: std::sync::atomic::AtomicPtr<Theme> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// 当前主题。渲染路径上到处都要取色，用全局开关比把 `Theme` 传进每个函数省事得多。
pub(crate) fn th() -> &'static Theme {
    let p = CURRENT.load(Ordering::Relaxed);
    if p.is_null() {
        // 还没 `refresh()` 过（极端情况：测试直接调 th()）就先按内置表算一遍
        return base(DARK_MODE.load(Ordering::Relaxed));
    }
    // SAFETY: 指针只会被 `refresh()` 换成新泄漏出来的 `Box::into_raw`，永不释放。
    unsafe { &*p }
}

pub(crate) fn base(dark: bool) -> &'static Theme {
    if dark { &DARK } else { &LIGHT }
}

/// 现在实际画的是暗色吗。gpui-kit 的组件（下拉、对话框）要按这个跟着切明暗。
pub(crate) fn is_dark() -> bool {
    DARK_MODE.load(Ordering::Relaxed)
}

/// 换一套覆盖项并立即生效（`None` = 回到内置主题）。
pub(crate) fn set_overrides(items: Vec<(String, u32)>) {
    if let Ok(mut g) = OVERRIDES.lock() {
        *g = items;
    }
    refresh();
}

/// 按「内置底色 + 当前覆盖项」重算当前主题。改主题/改覆盖项后都要调。
pub(crate) fn refresh() {
    let dark = DARK_MODE.load(Ordering::Relaxed);
    let mut t = *base(dark);
    if let Ok(g) = OVERRIDES.lock() {
        for (k, v) in g.iter() {
            if let Some(slot) = field_mut(&mut t, k) {
                *slot = *v;
            }
        }
    }
    let leaked = Box::into_raw(Box::new(t));
    let old = CURRENT.swap(leaked, Ordering::Relaxed);
    // 旧表故意不释放：`th()` 返回的引用可能还活在这一帧的绘制里。
    let _ = old;
}
