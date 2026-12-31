// 绘制热路径刻意用元组传参：拆 struct 只会多一层字段名，抽 context 结构体要来回传可变引用。
#![allow(clippy::type_complexity, clippy::too_many_arguments)]
// 发布版是 GUI 子系统（双击不弹黑框）；带 `--register` 这类开关从终端启动时由 `console` 挂回父控制台。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! GPUI 视图层：把字形宽度喂回 `markdocs-core`、把排好的行画出来、把平台输入转成编辑操作。
//! 排版决策留在 core，所以排版能在无窗口的 CI 里测，换视图层也不牵动编辑内核。

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gpui::prelude::*;
use gpui::{
    App, BorderStyle, Bounds, Context, CursorStyle, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, FontStyle, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathBuilder, PathPromptOptions, Pixels, Point, RenderImage,
    SharedString, StrikethroughStyle, Style as GpuiStyle, TextAlign, UTF16Selection,
    UnderlineStyle, Window, WindowOptions, actions, font, point, px, rgb, rgba, size,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_platform::application;

use ctxmenu::{CtxAction, CtxMenu, CtxRow};
use markdocs_core::editor::{Editor, TableOp};
use markdocs_core::inline;
use markdocs_core::layout::{Metrics, Piece};
use markdocs_core::model::{Block, BlockKind, Document, Style as MdStyle};
use markdocs_core::offsets;

mod assets;
mod assets_gc;
mod assoc;
mod book_check;
mod book_export;
mod changelog;
mod clipboard;
mod combo;
mod command;
mod console;
mod ctxmenu;
mod dialogs;
mod disk_diff;
mod drafts;
mod draw;
mod folds;
mod fonts;
mod history;
mod i18n;
mod image;
mod keymap;
mod link_preview;
mod menu;
mod nav;
mod net;
mod outline;
mod palette;
mod pdf;
mod persist;
mod picgo;
mod projfind;
mod render;
mod settings;
mod single;
mod status;
mod tab;
#[cfg(test)]
mod tests_ui;
mod theme;
mod theme_file;
mod update;
mod util;
mod window_chrome;

use assoc::*;
use draw::{plan_content_left, task_box_at};
use fonts::*;
use image::*;
use outline::*;
use persist::*;
use single::*;
use tab::{Doc, TabDrag, TabGhost};
use theme::*;
use util::*;
const CONTENT_WIDTH: f32 = 760.0;
const MARGIN: f32 = 48.0;
/// 折行后续行的悬挂缩进（逻辑像素）
const CONT_INDENT: f32 = 18.0;

actions!(
    markdocs,
    [
        Backspace,
        DeleteForward,
        InsertNewline,
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        SelectLeft,
        SelectRight,
        SelectAll,
        Undo,
        Redo,
        ToggleBold,
        Save,
        OpenFile,
        SaveAs,
        Find,
        FindPrev,
        Replace,
        ReplaceAll,
        ProjectReplace,
        Escape,
        Indent,
        Outdent,
        LineStart,
        LineEnd,
        DocStart,
        DocEnd,
        ToggleOutline,
        OutlineFilter,
        ToggleTheme,
        ToggleRecent,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ExportHtml,
        NewTab,
        CloseTab,
        NextTab,
        PrevTab,
        TogglePalette,
        ToggleCommands,
        ToggleExportPanel,
        ToggleBacklinks,
        RenameFile,
        ToggleSource,
        OpenSettings,
        ToggleReadOnly,
        ToggleHeadingNumbers,
        // 剪贴板（gpui 0.3.0 在 Windows 上不派发这四个键，得我们自己接）
        Copy,
        Cut,
        Paste,
        PastePlain,
        CopyMarkdown,
        CopyHtml,
        // 格式与选区
        ToggleItalic,
        ToggleInlineCode,
        ToggleStrike,
        InsertLink,
        Heading1,
        Heading2,
        Heading3,
        Heading4,
        Heading5,
        Heading6,
        Paragraph,
        HeadingUp,
        HeadingDown,
        ClearFormat,
        SelectWord,
        SelectLine,
        SelectStyle,
        SelectParagraph,
        MoveBlockUp,
        MoveBlockDown,
        MoveSectionUp,
        MoveSectionDown,
        InsertTable,
        TableRowAbove,
        TableRowBelow,
        TableRowDelete,
        TableColLeft,
        TableColRight,
        TableColDelete,
        BlockQuote,
        BlockBullet,
        BlockOrdered,
        BlockTask,
        InsertCodeBlock,
        InsertDivider,
        // 写作模式
        FocusMode,
        Typewriter,
        ZenMode,
        Fullscreen,
    ]
);

/// 导出的取材范围：当前文档单篇，或者整个项目成书
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportScope {
    Doc,
    Book,
}

/// 导出产物形态
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportKind {
    Html,
    Pdf,
    Docx,
    Epub,
    Site,
}

/// 菜单「导出」/ 导出面板里的一个出口：范围 + 形态
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ExportJob {
    scope: ExportScope,
    kind: ExportKind,
}

impl ExportJob {
    fn doc(kind: ExportKind) -> Self {
        Self {
            scope: ExportScope::Doc,
            kind,
        }
    }

    fn book(kind: ExportKind) -> Self {
        Self {
            scope: ExportScope::Book,
            kind,
        }
    }

    fn target(self) -> markdocs_core::export::Target {
        use markdocs_core::export::Target;
        match self.kind {
            ExportKind::Html | ExportKind::Pdf => Target::Html,
            ExportKind::Docx => Target::Docx,
            ExportKind::Epub => Target::Epub,
            ExportKind::Site => Target::Site,
        }
    }

    fn suggested(self, book: &markdocs_core::export::Book) -> String {
        let stem = book_export::safe_name_of(&book.effective_title());
        match self.kind {
            ExportKind::Html => format!("{stem}.html"),
            ExportKind::Pdf => format!("{stem}.pdf"),
            ExportKind::Docx => format!("{stem}.docx"),
            ExportKind::Epub => format!("{stem}.epub"),
            ExportKind::Site => String::new(),
        }
    }

    fn is_dir(self) -> bool {
        matches!(self.kind, ExportKind::Site)
    }

    fn ok_verb(self) -> &'static str {
        match (self.scope, self.kind) {
            (ExportScope::Doc, ExportKind::Html) => "已导出 HTML（当前文档）",
            (ExportScope::Doc, ExportKind::Pdf) => "已导出 PDF（当前文档）",
            (ExportScope::Doc, ExportKind::Docx) => "已导出 Word（当前文档）",
            (ExportScope::Book, ExportKind::Html) => "已导出 HTML（整书）",
            (ExportScope::Book, ExportKind::Pdf) => "已导出 PDF（整书）",
            (ExportScope::Book, ExportKind::Docx) => "已导出 Word（整书）",
            (ExportScope::Book, ExportKind::Epub) => "已导出 EPUB",
            (ExportScope::Book, ExportKind::Site) => "已生成静态网站",
            // 单篇没有 EPUB / 站点：菜单里不给入口，这里只是兜底
            (ExportScope::Doc, _) => "已导出",
        }
    }
}

/// 自动保存：改动停手这么久才写，避免边打边落盘
const AUTO_IDLE: std::time::Duration = std::time::Duration::from_millis(1500);

#[derive(Clone, Copy, PartialEq, Eq)]
enum AutoState {
    Clean,
    Waiting,
    Saved,
    /// 磁盘被外部改过：自动保存停手，等人工决定覆盖
    Conflict,
    /// 写盘失败（只读 / 磁盘满 / 路径失效）：不能混报成「磁盘已变更」
    Error,
}

struct AutoSave {
    state: AutoState,
    /// (最后一次看到的 revision, 看到它的时刻)
    seen: Option<(u64, std::time::Instant)>,
    at: Option<std::time::Instant>,
    error: Option<String>,
}

impl Default for AutoSave {
    fn default() -> Self {
        Self {
            state: AutoState::Clean,
            seen: None,
            at: None,
            error: None,
        }
    }
}

impl AutoSave {
    /// 状态栏文案：(文字, 是否告警)。`Clean` 时不占位，留给原来的提示。
    fn hint(&self) -> Option<(String, bool)> {
        match self.state {
            AutoState::Clean => None,
            AutoState::Waiting => Some(("● 未保存 · 即将自动保存".to_string(), true)),
            AutoState::Saved => Some(("✓ 已自动保存".to_string(), false)),
            AutoState::Conflict => Some(("⚠ 磁盘已变更 · Ctrl+S 覆盖".to_string(), true)),
            AutoState::Error => Some((
                format!(
                    "⚠ 自动保存失败{} · Ctrl+S 重试",
                    self.error.as_deref().unwrap_or("")
                ),
                true,
            )),
        }
    }
}

/// 表格列宽最小像素：再窄就只剩一条竖线，没法点回去
const COL_MIN: f32 = 40.0;

/// 正在拖的表格列边界：基准列宽和按下的 x 定住，后续全按增量算，
/// 这样中途卡一下也不会累积漂移。
struct ColDrag {
    block: usize,
    col: usize,
    base: Vec<f32>,
    x: f32,
}

struct MarkDocs {
    editor: Editor,
    focus_handle: FocusHandle,
    last_bounds: Option<Bounds<Pixels>>,
    last_caret: Option<Bounds<Pixels>>,
    /// 打字机模式记住「上一帧光标在哪一段」：只有真的换段才回中
    tw_block: Option<usize>,
    selecting: bool,
    /// 拖选起点：按下时的光标，拖动期间挂到 `editor.anchor` 上
    sel_anchor: Option<markdocs_core::Caret>,
    path: Option<std::path::PathBuf>,
    status: Option<String>,
    /// 上次保存（或打开）时的 `editor.revision`，用来判定「未保存」
    saved_rev: u64,
    /// 上次写进盘里的全文（区间写的基准，见 `markdocs_core::store`）
    disk_text: Option<String>,
    /// 上一次设置的窗口标题，避免每帧都调 SetWindowText
    title_cache: String,
    images: HashMap<String, Option<Arc<RenderImage>>>,
    /// 本帧的图片解码额度，prepaint 开头重置
    image_budget: u32,
    /// 逐帧各解一张：首屏多张大图一次解完会把首帧拖到几百毫秒
    image_pending: Vec<String>,
    /// 相对路径图片的基准目录（文档所在目录）
    base_dir: Option<std::path::PathBuf>,
    pending_close: bool,
    /// 有未保存改动时打开别的文件：先弹确认，选中路径暂存在这里
    open_confirm: bool,
    pending_open: Option<std::path::PathBuf>,
    /// 关窗确认里转的另存为：存完直接关窗，别再让用户点一次
    close_after_save_as: bool,
    /// 拖标签时插入位置落在第几个标签前面（画那条竖线用）
    tab_drop_hint: Option<usize>,
    /// 挂在 `Root` 对话框栈上的模态框，`dialogs.rs` 每帧对齐
    opened_dialog: Option<dialogs::DialogKind>,
    /// 确认流程走完置位，第二次 `should_close` 直接放行
    force_close: bool,
    search_open: bool,
    search_query: String,
    /// (块, 起始字节, 结束字节)
    search_hits: Vec<(usize, usize, usize)>,
    search_cur: usize,
    /// 区分大小写（`Ctrl+Alt+C` 或查找面板的 `Aa`）
    search_case: bool,
    search_whole_word: bool,
    search_regex: bool,
    replace_open: bool,
    rename_open: bool,
    /// 不含 `.md`
    rename_buf: String,
    rename_input: Option<Entity<InputState>>,
    /// 回车落到这里：下一次 `sync_dialog` 有 window 时才执行改名
    rename_submit: bool,
    replace_with: String,
    /// 0 = 查找串，1 = 替换串
    replace_focus: u8,
    projfind: projfind::ProjFind,
    task_boxes: Vec<(usize, Bounds<Pixels>)>,
    /// 表格列边界（块下标, 左边列号, 矩形）：躲鼠标上去变宽窄、双击回自适应
    col_grips: Vec<(usize, usize, Bounds<Pixels>)>,
    col_hover: Option<(usize, usize)>,
    /// 发布前检查面板是否打开（面板本体在 `book_check.rs`）
    book_check_open: bool,
    /// 链接预览的一句话摘要，按 href 缓存（`link_preview.rs`）
    link_info_cache: Option<(String, String)>,
    /// 磁盘 / 内存对照面板是否打开
    disk_diff_open: bool,
    /// 对照面板要显示的内容（历史版本对照与磁盘对照共用一套渲染）
    diff_view: Option<crate::disk_diff::DiffView>,
    asset_gc_open: bool,
    col_drag: Option<ColDrag>,
    /// 上一次按下的列边界，用来认双击（GPUI 不在事件里给 click_count）
    col_dbl: Option<(std::time::Instant, usize, usize)>,
    /// 代码块头部条，整条 = 折叠/展开
    fold_boxes: Vec<(usize, Bounds<Pixels>)>,
    lang_boxes: Vec<(usize, Bounds<Pixels>)>,
    /// `None` = 菜单关着
    lang_menu: Option<usize>,
    /// 远程图失败的占位框，点它 = 清记录重抓
    image_fail_boxes: Vec<(Bounds<Pixels>, String)>,
    /// 正文右键菜单：位置 + 当前光标块能用的动作
    ctx_menu: Option<CtxMenu>,
    /// `Ctrl+Shift+L` 进入输入态，Esc 退出
    outline_filter: String,
    /// 打字期间字符不进文档
    outline_filter_on: bool,
    outline_scroll_rows: f32,
    recent: Vec<std::path::PathBuf>,
    show_recent: bool,
    /// 句柄指向 gpui-kit 的 `Root`，`SettingsWindow` 在它里面
    settings_window: Option<gpui::WindowHandle<gpui_kit::component::Root>>,
    settings_tab: settings::SettingsTab,
    palette: palette::Palette,
    cmd: command::CommandPalette,
    /// 活动标签那一格是 `None`：它的状态就在 `self.editor` 等字段里，
    /// 这样既有编辑代码不必改成「先取活动 Doc」。
    tabs: Vec<Option<Doc>>,
    active_tab: usize,
    /// 保存前比对 mtime 判断文件被外部改过；不用文件监听，改名不会产生内容事件
    disk_seen: Option<(std::path::PathBuf, u64)>,
    /// 已经提示过一次，再按保存就照写，不自动合并
    confirm_overwrite: bool,
    /// (revision, 时间)：同一版本不重写，两版之间至少 3 秒
    draft_last: Option<(u64, std::time::Instant)>,
    auto: AutoSave,
    /// (revision, 字数)：只在 revision 变化时重算
    word_cache: (u64, usize),
    menu_open: bool,
    theme_menu: bool,
    /// 0 文件 / 1 编辑 / 2 视图；`None` = 都没展开
    open_group: Option<usize>,
    /// 只有「文件 → 导出 ▸」这一行有子菜单
    open_submenu: Option<usize>,
    export_panel_open: bool,
    /// 历史版本对话框：打开时取一次快照列表（时间文案, 文件）
    history_open: bool,
    /// 已载入一份历史快照但还没决定写回：此时暂停自动保存与崩溃草稿，
    /// 否则停手 1.5 秒就会把旧版本静默覆盖到当前 `.md`
    history_preview: bool,
    history_rows: Vec<(String, std::path::PathBuf)>,
    nav_open: bool,
    /// 0 = 项目，1 = 内容大纲
    nav_pane: u8,
    nav_resizing: bool,
    /// 最近的 `.git` 仓库根，其次 `project.md` 所在目录
    project_root: Option<std::path::PathBuf>,
    /// `project.md` 的 title，没有就用目录名
    project_title: String,
    /// 打开/保存/切标签时刷新，渲染路径不扫盘
    nav_nodes: Vec<nav::NavEntry>,
    project_words: usize,
    project_words_at: Option<std::time::Instant>,
}

/// 只有纯文本包一层 `<html><body>` 的不算有结构：那种情况走 HTML → Markdown 会丢掉原文换行。
fn looks_like_markup(html: &str) -> bool {
    const TAGS: [&str; 14] = [
        "<p", "<h1", "<h2", "<h3", "<h4", "<h5", "<h6", "<ul", "<ol", "<li", "<table", "<strong",
        "<b>", "<a ",
    ];
    let lower = html.to_ascii_lowercase();
    TAGS.iter().any(|t| lower.contains(t))
}

/// 文件的修改时间（毫秒）。读不到就是 `None`。
fn mtime_of(path: &std::path::Path) -> Option<u64> {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
}

/// 写盘失败的可读原因，手动保存和自动保存共用。
fn io_error_detail(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => format!("（只读或没有权限）：{e}"),
        _ => format!("：{e}"),
    }
}

impl Focusable for MarkDocs {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// 语言菜单里能选的名字。前四个是着色器真正认识的，后面这些选上只是改标签
const LANGUAGES: &[(&str, &str)] = &[
    ("纯文本", ""),
    ("Rust", "rust"),
    ("JavaScript", "js"),
    ("Python", "python"),
    ("Shell", "sh"),
    ("JSON", "json"),
    ("YAML", "yaml"),
    ("SQL", "sql"),
    ("Go", "go"),
    ("C", "c"),
    ("C++", "cpp"),
    ("Java", "java"),
    ("HTML", "html"),
    ("CSS", "css"),
    ("Markdown", "md"),
    ("Diff", "diff"),
    ("TOML", "toml"),
];

/// 侧栏点击命中：给相对窗口顶部的 y，算出第几行（固定行高，不做折行）
impl MarkDocs {
    /// 按当前活动文档重新探测项目根、标题与导航树。
    /// 打开/保存/切标签/关标签后调用；渲染路径不碰磁盘。
    fn sync_project(&mut self) {
        self.project_root = self
            .path
            .as_ref()
            .and_then(|p| markdocs_core::project::project_root_for(p));
        self.project_title = self
            .project_root
            .as_ref()
            .map(|r| nav::project_title(r))
            .unwrap_or_default();
        image::set_doc_root(self.project_root.clone());
        self.nav_nodes = match &self.project_root {
            Some(r) => nav::scan(r),
            None => Vec::new(),
        };
        // 不在项目里的单文件没有项目树可看，页签直接落在大纲上
        if self.project_root.is_none() {
            self.nav_pane = 1;
        }
        self.project_words_at = None;
    }

    fn nav_visible(&self) -> bool {
        // 只看开关：没有打开文件也留着这一栏（和 Typora 一样），否则关掉最后一个标签后整栏会跳没
        self.nav_open && !self.pending_close && !crate::persist::zen()
    }

    fn export_title(&self) -> String {
        if !self.project_title.is_empty() {
            return self.project_title.clone();
        }
        self.path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "未命名书籍".to_string())
    }

    fn scroll_by(&mut self, dy: f64, cx: &mut Context<Self>) {
        self.editor.scroll_by(dy);
        cx.notify();
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        // 大纲过滤输入态：退格删过滤词（一个字符，不是一行）
        if self.outline_filter_on {
            self.outline_filter.pop();
            self.outline_scroll_rows = 0.0;
            cx.notify();
            return;
        }
        // 命令面板开着时，退格删的是过滤串
        if self.cmd.open {
            self.cmd.pop();
            cx.notify();
            return;
        }
        // 快速打开面板开着时，退格删的是过滤串
        if self.palette.open {
            self.palette.pop();
            cx.notify();
            return;
        }
        // 查找面板开着时，退格删的是查询串
        if self.search_open {
            if self.replace_open && self.replace_focus == 1 {
                self.replace_with.pop();
            } else {
                self.search_query.pop();
                self.refind();
            }
            cx.notify();
            return;
        }
        // 空的一对括号/引号：一次退格删两个，别留半个
        if self.editor.pair_backspace() {
            cx.notify();
            return;
        }
        self.editor.backspace();
        cx.notify();
    }

    /// 重算命中并跳到第一个
    fn refind(&mut self) {
        // 项目范围：命中从磁盘扫描来，文档里的命中列表作废
        if self.projfind.project {
            self.search_hits.clear();
            self.search_cur = 0;
            let root = self.project_root.clone().or_else(|| {
                self.path
                    .as_ref()
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            });
            if let Some(root) = root {
                let q = self.search_query.clone();
                self.projfind.recompute(&root, &q);
            }
            return;
        }
        self.search_hits = if self.search_query.is_empty() {
            Vec::new()
        } else {
            self.editor.find_with(&self.search_query, self.find_opts())
        };
        self.search_cur = 0;
        self.jump_to_hit();
    }

    fn jump_to_hit(&mut self) {
        if let Some((block, start, _)) = self.search_hits.get(self.search_cur).copied() {
            self.editor.set_caret(block, start);
            self.editor.reveal_caret();
        }
    }

    fn find(&mut self, _: &Find, _: &mut Window, cx: &mut Context<Self>) {
        self.search_open = true;
        self.replace_open = false;
        self.replace_focus = 0;
        self.projfind.close();
        self.refind();
        cx.notify();
    }

    /// Ctrl+H：打开替换面板（查找面板的超集，共用命中列表）
    fn replace(&mut self, _: &Replace, _: &mut Window, cx: &mut Context<Self>) {
        self.search_open = true;
        self.replace_open = true;
        self.replace_focus = 0;
        self.projfind.leave_project();
        self.refind();
        cx.notify();
    }

    /// Ctrl+Shift+H：整个项目的查找替换（跨文件，面板里带「文件 / 命中」结果列表）
    fn project_replace(&mut self, _: &ProjectReplace, _: &mut Window, cx: &mut Context<Self>) {
        self.search_open = true;
        self.replace_open = true;
        self.replace_focus = 0;
        self.projfind.enter_project();
        self.refind();
        cx.notify();
    }

    /// 切换替换的作用范围：当前文档 ↔ 整个项目
    fn toggle_replace_scope(&mut self, cx: &mut Context<Self>) {
        if self.projfind.project {
            self.projfind.leave_project();
            self.status = Some("替换范围：当前文档".to_string());
        } else {
            self.projfind.enter_project();
            self.status = Some("替换范围：整个项目（Ctrl+Enter 执行）".to_string());
        }
        self.refind();
        cx.notify();
    }

    /// 把项目替换计划真正写到磁盘：先拦未保存改动，写完重载被改过的文档
    fn apply_project_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_query.is_empty() {
            return;
        }
        // 编辑器里有没保存的改动时不能动磁盘：替换完再 Ctrl+S 会把改好的部分又盖回去
        let dirty = self.editor.revision != self.saved_rev
            || self.tabs.iter().flatten().any(|d| d.is_dirty());
        if dirty {
            self.status = Some("有未保存的改动：先 Ctrl+S 保存，再替换整个项目".to_string());
            cx.notify();
            return;
        }
        let Some(root) = self.project_root.clone().or_else(|| {
            self.path
                .as_ref()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        }) else {
            self.status = Some("当前文档不在项目里，没法替换整个项目".to_string());
            cx.notify();
            return;
        };
        let with = self.replace_with.clone();
        let query = self.search_query.clone();
        let msg = self
            .projfind
            .apply(&with, &projfind::backup_dir(), &root, &query);
        let written = self.projfind.written.clone();

        // 被改过的文档重新从磁盘读一遍：不清掉的话编辑器里还是旧内容，再保存就白改了
        if let Some(p) = self.path.clone() {
            if written.iter().any(|w| w == &p) {
                if let Ok(src) = std::fs::read_to_string(&p) {
                    let base = self.base_dir.clone();
                    self.editor = build_editor(window, &src, base.as_deref(), Some(&p));
                    self.saved_rev = self.editor.revision;
                    self.disk_seen = mtime_of(&p).map(|m| (p.clone(), m));
                    self.images.clear();
                    self.image_pending.clear();
                    self.last_caret = None;
                }
            }
        }
        for t in self.tabs.iter_mut() {
            let Some(d) = t else { continue };
            let Some(p) = d.path.clone() else { continue };
            if !written.contains(&p) {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&p) else {
                continue;
            };
            let base = d.base_dir.clone();
            d.editor = build_editor(window, &src, base.as_deref(), Some(&p));
            d.saved_rev = d.editor.revision;
        }
        self.search_hits.clear();
        self.status = Some(msg);
        cx.notify();
    }

    /// 切换区分大小写：立刻按新口径重算命中
    fn toggle_search_case(&mut self, cx: &mut Context<Self>) {
        self.search_case = !self.search_case;
        self.refind();
        cx.notify();
    }

    /// 切换「整词」：只命中前后不是字母数字下划线的那些
    fn toggle_search_whole_word(&mut self, cx: &mut Context<Self>) {
        self.search_whole_word = !self.search_whole_word;
        self.refind();
        cx.notify();
    }

    /// 切换正则查找：写坏的正则在状态栏提示，不静默给空结果
    fn toggle_search_regex(&mut self, cx: &mut Context<Self>) {
        self.search_regex = !self.search_regex;
        if self.search_regex
            && !self.search_query.is_empty()
            && !self.editor.regex_valid(&self.search_query)
        {
            self.status = Some("正则写错了：换回普通查找或改一下写法".to_string());
        }
        self.refind();
        cx.notify();
    }

    /// 当前查找开关
    fn find_opts(&self) -> markdocs_core::editor::FindOpts {
        markdocs_core::editor::FindOpts {
            case_sensitive: self.search_case,
            whole_word: self.search_whole_word,
            regex: self.search_regex,
        }
    }

    /// 替换当前命中，然后跳到下一个（替换后长度可能变化，重算命中列表）
    fn replace_current(&mut self) {
        let Some((block, start, end)) = self.search_hits.get(self.search_cur).copied() else {
            return;
        };
        let with = self.replace_with.clone();
        if self.editor.replace_range(block, start, end, &with) {
            // 替换后偏移全变了：重算命中，光标停到「原位置之后的下一个」
            let keep = self.search_cur;
            self.search_query_unchanged_refind();
            if !self.search_hits.is_empty() {
                self.search_cur = keep.min(self.search_hits.len() - 1);
                // 若刚替换的位置已不再是命中，往后找一个更靠后的命中
                if let Some((b, s, _)) = self.search_hits.get(self.search_cur).copied() {
                    if b < block || (b == block && s < start) {
                        self.search_cur = (self.search_cur + 1) % self.search_hits.len();
                    }
                }
                self.jump_to_hit();
            }
        }
    }

    /// 重算命中但不动光标（替换流程里自己决定停在哪）
    fn search_query_unchanged_refind(&mut self) {
        self.search_hits = if self.search_query.is_empty() {
            Vec::new()
        } else {
            self.editor.find_with(&self.search_query, self.find_opts())
        };
    }

    /// Ctrl+Enter：全部替换（整篇一条撤销；项目范围时是跨文件批量替换）
    fn replace_all(&mut self, _: &ReplaceAll, window: &mut Window, cx: &mut Context<Self>) {
        if !self.replace_open || self.search_query.is_empty() {
            return;
        }
        if self.projfind.project {
            self.apply_project_replace(window, cx);
            return;
        }
        let n = self.editor.replace_all_opts(
            &self.search_query,
            &self.replace_with.clone(),
            self.find_opts(),
        );
        self.status = Some(if n == 0 {
            format!("没有找到 “{}”", self.search_query)
        } else {
            format!("已替换 {n} 处（Ctrl+Z 可整体撤销）")
        });
        self.search_hits.clear();
        self.search_cur = 0;
        cx.notify();
    }

    /// 下一个命中，越界回到第一个
    fn find_next(&mut self) {
        if self.search_hits.is_empty() {
            return;
        }
        self.search_cur = (self.search_cur + 1) % self.search_hits.len();
        self.jump_to_hit();
    }

    /// 上一个命中，越界回到最后一个（Shift+Enter / 面板上的 ↑）
    fn find_prev(&mut self) {
        if self.search_hits.is_empty() {
            return;
        }
        let n = self.search_hits.len();
        self.search_cur = (self.search_cur + n - 1) % n;
        self.jump_to_hit();
    }

    /// Shift+Enter：查找面板里回到上一个命中；面板没开就当作普通回车
    fn find_prev_action(&mut self, _: &FindPrev, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_open {
            self.find_prev();
            cx.notify();
            return;
        }
        self.newline(&InsertNewline, window, cx);
    }

    /// 关掉查找 / 替换面板（面板右上角 × 与 Esc 共用）
    fn close_find(&mut self) {
        self.search_open = false;
        self.search_hits.clear();
        self.search_cur = 0;
        self.replace_open = false;
        self.replace_with.clear();
        self.replace_focus = 0;
        self.projfind.close();
    }

    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        // 输入法组合中按 Esc：先只取消这一串拼音（不能顺手把查找面板也关了）
        if self.editor.composition.is_some() {
            self.editor.composition = None;
            cx.notify();
            return;
        }
        // 右键菜单：Esc 只收它
        if self.ctx_menu.take().is_some() {
            cx.notify();
            return;
        }
        // 菜单下拉 / 主题下拉 / 导出面板：Esc 先收最上层的浮层，别顺手把查找也关了
        if self.menu_open || self.theme_menu || self.export_panel_open {
            self.menu_open = false;
            self.theme_menu = false;
            self.open_submenu = None;
            self.open_group = None;
            self.export_panel_open = false;
            cx.notify();
            return;
        }
        // 大纲过滤输入态：Esc 退出输入、保留过滤词；再按一次清空
        if self.outline_filter_on {
            self.outline_filter_on = false;
            cx.notify();
            return;
        }
        // 改名浮层：Esc 只收浮层
        if self.rename_open {
            self.rename_cancel(cx);
            return;
        }
        // 反链面板：Esc 只收面板
        if self.palette.backlinks_open {
            self.palette.backlinks_open = false;
            cx.notify();
            return;
        }
        // 命令面板：Esc 只收面板
        if self.cmd.open {
            self.cmd.close();
            cx.notify();
            return;
        }
        // 快速打开面板：Esc 只收面板
        if self.palette.open {
            self.palette.close();
            cx.notify();
            return;
        }
        // 历史版本预览：Esc 放弃回退，把磁盘上的当前版本读回来
        if self.history_preview {
            self.cancel_history_preview(window, cx);
            return;
        }
        // 副光标：再按一次 Esc 收回单光标
        if !self.editor.extra.is_empty() {
            self.editor.clear_extra();
            cx.notify();
            return;
        }
        self.close_find();
        cx.notify();
    }

    fn indent(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        // 替换面板开着时，Tab 在「查找」「替换为」两个框之间切换
        if self.replace_open {
            self.replace_focus = 1 - self.replace_focus;
            cx.notify();
            return;
        }
        // 表格里 Tab 是「下一格」；在一对定界符中间是「跳出配对」；其余才缩进
        if !self.editor.table_tab(false) && !self.editor.smart_tab() {
            self.editor.indent();
        }
        self.editor.reveal_caret();
        cx.notify();
    }

    fn outdent(&mut self, _: &Outdent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.table_tab(true) {
            self.editor.outdent();
        }
        self.editor.reveal_caret();
        cx.notify();
    }

    fn insert_table(&mut self, _: &InsertTable, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.insert_table(3);
        self.editor.reveal_caret();
        cx.notify();
    }

    fn transform_text(&mut self, t: markdocs_core::transform::Transform, cx: &mut Context<Self>) {
        if self.editor.transform_selection(t) {
            self.editor.reveal_caret();
        }
        cx.notify();
    }

    fn table_op(&mut self, op: TableOp, cx: &mut Context<Self>) {
        self.editor.table_edit(op);
        self.editor.reveal_caret();
        cx.notify();
    }

    fn table_row_above(&mut self, _: &TableRowAbove, _: &mut Window, cx: &mut Context<Self>) {
        self.table_op(TableOp::RowAbove, cx);
    }

    fn table_row_below(&mut self, _: &TableRowBelow, _: &mut Window, cx: &mut Context<Self>) {
        self.table_op(TableOp::RowBelow, cx);
    }

    fn table_row_delete(&mut self, _: &TableRowDelete, _: &mut Window, cx: &mut Context<Self>) {
        self.table_op(TableOp::DeleteRow, cx);
    }

    fn table_col_left(&mut self, _: &TableColLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.table_op(TableOp::ColLeft, cx);
    }

    fn table_col_right(&mut self, _: &TableColRight, _: &mut Window, cx: &mut Context<Self>) {
        self.table_op(TableOp::ColRight, cx);
    }

    fn table_col_delete(&mut self, _: &TableColDelete, _: &mut Window, cx: &mut Context<Self>) {
        self.table_op(TableOp::DeleteCol, cx);
    }

    fn line_start(&mut self, _: &LineStart, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_line_start(false);
        self.editor.reveal_caret();
        cx.notify();
    }

    fn line_end(&mut self, _: &LineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_line_end(false);
        self.editor.reveal_caret();
        cx.notify();
    }

    /// Ctrl+Home / Ctrl+End：整篇开头结尾。末尾那��在大文档下可能还没排，
    /// 先把它补出来，总高度才是真值，滚到底才不会停在半路。
    fn doc_start(&mut self, _: &DocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_doc_edge(false, false);
        self.editor.reveal_caret();
        cx.notify();
    }

    fn doc_end(&mut self, _: &DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_doc_edge(true, false);
        self.editor.reveal_doc_end();
        cx.notify();
    }

    fn toggle_outline(&mut self, _: &ToggleOutline, _: &mut Window, cx: &mut Context<Self>) {
        // 「大纲」只切页，不再顺手收起整栏：整栏开关在标题栏 ▤ 和状态栏图标上
        self.nav_open = true;
        self.nav_pane = 1;
        self.outline_scroll_rows = 0.0;
        persist::set_nav_open(true);
        persist::set_nav_pane(1);
        ui_save();
        cx.notify();
    }

    /// `Ctrl+/`：渲染 ↔ 源码。两边同一套 `Editor`，且修订号接着走，
    /// 所以选区/撤销/输入法照旧，来回切也不会被当成未保存改动。
    fn toggle_source(&mut self, _: &ToggleSource, _: &mut Window, cx: &mut Context<Self>) {
        if self.editor.source_mode {
            self.leave_source_mode();
        } else {
            self.enter_source_mode();
        }
        // 源码里没有图片块、任务框、折叠条，这些命中区域全部作废
        self.images.clear();
        self.image_pending.clear();
        self.task_boxes.clear();
        self.fold_boxes.clear();
        self.lang_boxes.clear();
        self.col_grips.clear();
        self.lang_menu = None;
        self.image_fail_boxes.clear();
        self.search_open = false;
        self.search_hits.clear();
        self.search_query.clear();
        self.last_caret = None;
        self.title_cache.clear();
        cx.notify();
    }

    /// 进源码模式：把整篇 markdown 装成一个块，光标按整篇偏移对位。
    fn enter_source_mode(&mut self) {
        let rev = self.editor.revision;
        let metrics = self.editor.layout.metrics().clone();
        let src = self.editor.markdown();
        let offset = self.editor.markdown_offset().min(src.len());
        let mut ed = Editor::from_source(&src);
        ed.inherit_metrics(&metrics);
        ed.revision = rev;
        // 视口高度要接过来：新编辑器默认 0，`reveal_caret` 按 0 高的视口算
        // 会把光标顶到屏幕最上面，切过去就像「跳到了文首」。
        ed.viewport_height = self.editor.viewport_height;
        ed.set_markdown_offset(offset);
        ed.reveal_caret();
        self.editor = ed;
        self.status = Some("源码模式 · Ctrl+/ 回到渲染".to_string());
    }

    /// 退出源码模式：原文重新解析成块，光标回到原来的块和字节。
    fn leave_source_mode(&mut self) {
        let rev = self.editor.revision;
        let metrics = self.editor.layout.metrics().clone();
        let src = self.editor.source_text();
        let offset = self.editor.caret.byte.min(src.len());
        let mut ed = Editor::from_markdown(&src);
        ed.inherit_metrics(&metrics);
        ed.revision = rev;
        ed.viewport_height = self.editor.viewport_height;
        ed.set_markdown_offset(offset);
        ed.reveal_caret();
        self.editor = ed;
        self.status = Some("渲染模式 · Ctrl+/ 回到源码".to_string());
    }

    /// 大纲过滤（`Ctrl+Shift+L`）：左栏切到大纲页并进入输入态
    fn outline_filter_start(&mut self, _: &OutlineFilter, _: &mut Window, cx: &mut Context<Self>) {
        self.nav_open = true;
        self.nav_pane = 1;
        self.outline_filter_on = true;
        self.outline_scroll_rows = 0.0;
        // 顺手把侧栏打开了，就按「用户现在看到的样子」记下来
        persist::set_nav_open(true);
        persist::set_nav_pane(1);
        ui_save();
        cx.notify();
    }

    /// 快速打开（`Ctrl+P`）：全项目 Markdown 索引，输入即筛，回车打开
    fn toggle_palette(&mut self, _: &TogglePalette, _: &mut Window, cx: &mut Context<Self>) {
        // 第一次打开时先把索引建起来（换项目后才重建）
        if !self.palette.open {
            if let Some(p) = self.path.clone() {
                self.palette.sync_doc(&p);
            }
        }
        self.palette.toggle();
        if self.palette.open && self.palette_hint_needed() {
            self.status = Some("当前文档还没保存：索引覆盖它的目录".to_string());
        }
        cx.notify();
    }

    /// 面板里没有索引数据时（无路径文档）给个提示
    fn palette_hint_needed(&self) -> bool {
        self.path.is_none()
    }

    /// 命令面板（`Ctrl+Shift+P`）：`keymap::BINDS` 全表，输入即筛，回车即执行
    fn toggle_commands(&mut self, _: &ToggleCommands, _: &mut Window, cx: &mut Context<Self>) {
        self.cmd.toggle();
        cx.notify();
    }

    /// 斜杠命令的起手条件：空段落、看完渲染、不在表格/代码块里。
    /// `/` 在正文中间是普通字符，不能抢。
    fn slash_ready(&self) -> bool {
        if self.editor.source_mode {
            return false;
        }
        let Some(b) = self.editor.doc.blocks.get(self.editor.caret.block) else {
            return false;
        };
        matches!(b.kind, BlockKind::Paragraph) && b.text.trim().is_empty()
    }

    /// 执行命令面板里选中的动作。面板先关，再派发——不然浮层还挡着。
    fn run_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = keymap::action_of(id) else {
            return;
        };
        self.cmd.close();
        cx.notify();
        window.dispatch_action(action, &mut *cx);
    }

    /// 反链面板（`Ctrl+Shift+I`）：哪些笔记用 `[[本文]]` 指过来
    fn toggle_backlinks(&mut self, _: &ToggleBacklinks, _: &mut Window, cx: &mut Context<Self>) {
        if self.palette.backlinks_open {
            self.palette.backlinks_open = false;
            cx.notify();
            return;
        }
        let Some(p) = self.path.clone() else {
            self.status = Some("当前文档还没保存：反链要靠文件名匹配".to_string());
            cx.notify();
            return;
        };
        // 反链要先有索引；没建就顺手建一次（和双链着色一致）
        if !self.palette.ready() {
            self.palette.sync_doc(&p);
        }
        self.palette.load_backlinks(&p);
        self.palette.load_mentions(&p);
        self.palette.backlinks_open = true;
        let n = self.palette.backlinks.len();
        let m = self.palette.mentions.len();
        self.status = Some(match (n, m) {
            (0, 0) => "没有其他笔记引用本文".to_string(),
            _ => format!("反链 {n} 处 · 未链接提及 {m} 处 · ↑↓ 选 · Enter 打开 · Esc 关闭"),
        });
        cx.notify();
    }

    /// 反链面板里回车：切到引用方那份文件
    fn open_backlink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.palette.backlink_path_at(self.palette.backlink_cur) else {
            return;
        };
        self.palette.backlinks_open = false;
        self.open_path(&p, window, cx);
    }

    /// Ctrl+Shift+M：改名浮层（改完顺手改全库指向它的引用）
    fn open_rename(&mut self, _: &RenameFile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.path.clone() else {
            self.status = Some("当前文档还没保存，先 Ctrl+S 再改名".to_string());
            cx.notify();
            return;
        };
        self.rename_buf = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        self.rename_open = true;
        self.rename_submit = false;
        // 输入框交给 kit：光标、选区、IME 组合、剪贴板都由它管，主窗不再自己拦键盘
        let value = self.rename_buf.clone();
        let state = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(value, window, cx);
            state
        });
        cx.subscribe(&state, |this, state, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.rename_buf = state.read(cx).value().to_string();
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                this.rename_submit = true;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        self.rename_input = Some(state);
        self.status = Some("输入新文件名 · Enter 确认 · Esc 取消".to_string());
        cx.notify();
    }

    /// 文件 → 历史版本：取一次快照列表（面板里只管展示与点选）
    fn open_history(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.path.clone() else {
            self.status = Some("当前文档还没保存，先 Ctrl+S 再翻历史".to_string());
            cx.notify();
            return;
        };
        self.history_rows = history::list(&p)
            .into_iter()
            .map(|s| {
                // 只读元数据，不把 40 份大文档全文读进来数行
                let kb = std::fs::metadata(&s.path)
                    .map(|m| m.len() as f32 / 1024.0)
                    .unwrap_or(0.0);
                (format!("{kb:.1} KB · {}", history::ago(s.at)), s.path)
            })
            .collect();
        self.history_open = true;
        cx.notify();
    }

    /// 把一份快照载进编辑器。不碰磁盘：内容因此算未保存，Ctrl+S 才是写回。
    pub(crate) fn load_history(
        &mut self,
        snap: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = history::load(snap) else {
            self.status = Some("这份历史版本读不出来了".to_string());
            cx.notify();
            return;
        };
        self.history_open = false;
        self.history_preview = true;
        let (base, path) = (self.base_dir.clone(), self.path.clone());
        self.editor = build_editor(window, &md, base.as_deref(), path.as_deref());
        self.saved_rev = self.editor.revision;
        self.editor.revision += 1;
        self.images.clear();
        self.image_pending.clear();
        self.last_caret = None;
        self.auto = AutoSave::default();
        self.status = Some(i18n::t("history.preview").to_string());
        cx.notify();
    }

    /// Esc 放弃历史预览：重新从磁盘读回当前文档，磁盘内容一字不动。
    fn cancel_history_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_preview = false;
        if let Some(p) = self.path.clone() {
            if let Ok(src) = std::fs::read_to_string(&p) {
                let base = self.base_dir.clone();
                self.editor = build_editor(window, &src, base.as_deref(), Some(&p));
                self.saved_rev = self.editor.revision;
                self.disk_seen = mtime_of(&p).map(|m| (p.clone(), m));
                self.images.clear();
                self.image_pending.clear();
                self.last_caret = None;
            }
        }
        self.auto = AutoSave::default();
        self.status = Some(i18n::t("history.cancelled").to_string());
        cx.notify();
    }

    /// 收掉历史版本对话框。
    pub(crate) fn close_history(&mut self, cx: &mut Context<Self>) {
        self.history_open = false;
        cx.notify();
    }

    /// 收掉改名对话框：什么都不改，回编辑。
    pub(crate) fn rename_cancel(&mut self, cx: &mut Context<Self>) {
        self.rename_open = false;
        self.rename_submit = false;
        self.rename_input = None;
        self.status = Some(i18n::t("rename.cancelled").to_string());
        cx.notify();
    }

    /// 收掉「最近打开」对话框。
    pub(crate) fn close_recent(&mut self, cx: &mut Context<Self>) {
        self.show_recent = false;
        cx.notify();
    }

    /// 收掉代码块语言对话框。
    pub(crate) fn close_lang(&mut self, cx: &mut Context<Self>) {
        self.lang_menu = None;
        cx.notify();
    }

    pub(crate) fn close_export(&mut self, cx: &mut Context<Self>) {
        self.export_panel_open = false;
        cx.notify();
    }

    /// 执行改名：先落盘当前内容，再改文件名，最后批量改引用
    pub(crate) fn do_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = self.path.clone() else {
            self.rename_open = false;
            return;
        };
        let new_stem = self
            .rename_buf
            .trim()
            .trim_end_matches(".md")
            .trim_end_matches(".markdown")
            .trim()
            .to_string();
        let old_stem = old
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if new_stem.is_empty() {
            self.status = Some("新名字不能为空".to_string());
            cx.notify();
            return;
        }
        if new_stem == old_stem {
            self.rename_open = false;
            cx.notify();
            return;
        }
        // 文件名里不能有路径分隔符：这里只改名字，不搬目录
        if new_stem.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            self.status = Some("文件名里不能有 / \\ : * ? \" < > |".to_string());
            cx.notify();
            return;
        }
        let Some(dir) = old.parent().map(|d| d.to_path_buf()) else {
            return;
        };
        let new_path = dir.join(format!("{new_stem}.md"));
        if new_path.exists() {
            self.status = Some(format!("{} 已经存在，换个名字", new_path.display()));
            cx.notify();
            return;
        }
        // 有未保存改动先存：改名之后正文还挂在旧路径上，别丢东西
        if self.editor.revision != self.saved_rev {
            self.save_to(old.clone());
        }
        // 建索引（没建过就顺手建一次）
        if !self.palette.ready() {
            self.palette.sync_doc(&old);
        }
        let plan = self
            .palette
            .plan_rename(&old_stem, &new_stem, Some(old.as_path()), |p| {
                let src = std::fs::read_to_string(p).ok()?;
                let hash = markdocs_core::index::fnv1a(src.as_bytes());
                Some((src, hash))
            });
        let plan = match plan {
            Ok(p) => p,
            Err(e) => {
                self.status = Some(format!("改名中止：{e}"));
                cx.notify();
                return;
            }
        };
        // 先把引用写回；中途失败就按原文回滚，不留半改状态
        let orig: Vec<(std::path::PathBuf, String)> = plan
            .edits
            .iter()
            .filter_map(|e| {
                std::fs::read_to_string(&e.path)
                    .ok()
                    .map(|s| (e.path.clone(), s))
            })
            .collect();
        for (i, e) in plan.edits.iter().enumerate() {
            if std::fs::write(&e.path, &e.after).is_err() {
                for (p, back) in orig.iter().take(i) {
                    let _ = std::fs::write(p, back);
                }
                self.status = Some(format!("改引用失败：{} · 已回滚", e.path.display()));
                cx.notify();
                return;
            }
        }
        if let Err(err) = std::fs::rename(&old, &new_path) {
            self.status = Some(format!("改名失败：{err}"));
            cx.notify();
            return;
        }
        self.rename_open = false;
        self.rename_input = None;
        // 索引整片重建最省心：改名会同时影响双链解析、反链和快速打开的结果
        self.palette.rebuild(&dir);
        let n = plan.total();
        let skipped = plan.skipped.len();
        self.path = Some(new_path.clone());
        self.status = Some(format!(
            "已改名为 {}{}",
            new_path.file_name().unwrap_or_default().to_string_lossy(),
            match (n, skipped) {
                (0, 0) => "（没有引用需要改）".to_string(),
                (n, 0) => format!(" · 改了 {n} 处引用"),
                (n, s) => format!(" · 改了 {n} 处引用 · {s} 篇跳过（见文档说明）"),
            }
        ));
        // 文件句柄、草稿、最近列表都跟着新路径走
        recent_touch(&mut self.recent, &new_path);
        drafts::clear(&new_path);
        self.disk_seen = mtime_of(&new_path).map(|m| (new_path.clone(), m));
        self.saved_rev = self.editor.revision;
        self.sync_project();
        // 重新打开：标题栏、图片基准目录、项目树都按新路径刷新
        self.open_path(&new_path, window, cx);
    }

    /// 最近打开浮层（`Ctrl+Shift+R`）
    fn toggle_recent(&mut self, _: &ToggleRecent, _: &mut Window, cx: &mut Context<Self>) {
        self.recent = recent_load();
        self.show_recent = !self.show_recent;
        cx.notify();
    }

    /// 明暗主题切换：只翻一个全局开关，所有颜色下一次绘制就跟着变（排版完全不受影响）。
    fn toggle_theme(&mut self, _: &ToggleTheme, _: &mut Window, cx: &mut Context<Self>) {
        self.flip_theme(cx);
    }

    /// `Ctrl+T` 与设置页共用。从「跟随系统」按下去等于明确选了当前明暗的反面。
    fn flip_theme(&mut self, cx: &mut Context<Self>) {
        let dark = !DARK_MODE.load(Ordering::Relaxed);
        self.set_theme_mode(
            if dark {
                theme::ThemeMode::Dark
            } else {
                theme::ThemeMode::Light
            },
            cx,
        );
    }

    /// 换主题偏好：`跟随系统` 交给每帧校准，明色/暗色立刻生效
    fn set_theme_mode(&mut self, m: theme::ThemeMode, cx: &mut Context<Self>) {
        theme::set_mode(m);
        self.status = Some(
            match m {
                theme::ThemeMode::System => "主题：跟随系统",
                theme::ThemeMode::Light => "主题：明色",
                theme::ThemeMode::Dark => "主题：暗色",
            }
            .to_string(),
        );
        // 记住选择：下次启动不用再切一次
        ui_save();
        cx.notify();
    }

    /// 切外置主题：`None` 回内置；切换只重算配色，不重建窗口、不重排正文。
    fn apply_theme(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        match theme_file::set_active(name.as_deref()) {
            Ok(()) => {
                self.status = Some(match &name {
                    Some(n) => i18n::fill(i18n::t("status.theme"), "name", n),
                    None => i18n::fill(i18n::t("status.theme"), "name", i18n::t("set.builtin")),
                });
            }
            Err(e) => self.status = Some(format!("主题没换上：{e}")),
        }
        ui_save();
        cx.notify();
    }

    /// 在「内置 + 所有外置主题」之间轮换（设置浮层里那一个按钮）
    fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        let mut names: Vec<String> = vec![String::new()];
        names.extend(theme_file::list());
        let cur = theme_file::active_name().unwrap_or_default();
        let idx = names.iter().position(|n| *n == cur).unwrap_or(0);
        let next = names[(idx + 1) % names.len()].clone();
        let arg = if next.is_empty() { None } else { Some(next) };
        self.apply_theme(arg, cx);
    }

    /// 重新读一遍当前主题文件（改完颜色不用重启）
    fn reload_theme(&mut self, cx: &mut Context<Self>) {
        let cur = theme_file::active_name();
        self.apply_theme(cur, cx);
    }

    /// 切语言：`None` / `"zh"` / `"en"` 走内置，否则读 `langs\<id>.jsonc`。
    /// 文案是按帧查表的，所以切完只需要重画一次，标题栏宽度会随文字自然变化。
    fn apply_lang(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        match i18n::set_lang(id.as_deref()) {
            Ok(()) => self.status = Some(format!("语言：{}", i18n::current_name())),
            Err(e) => self.status = Some(format!("语言没换上：{e}")),
        }
        ui_save();
        self.reopen_settings_window(cx);
        cx.notify();
    }

    /// 标题栏 `⚙`：设置浮层开关
    /// Ctrl+,：设置窗的键盘入口（标题栏 ⚙ 和它同一处）
    fn open_settings_action(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(window, cx);
    }

    fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 设置是独立窗口：`⚙` 只负责开 / 抬到最前，关它由它自己的 ✕ /「关闭」/ Esc 管
        self.open_settings(window, cx);
    }

    /// 改行距：所有标签重排一遍再落盘
    fn set_ratio_pref(&mut self, ratio: f32, cx: &mut Context<Self>) {
        set_line_ratio(ratio);
        self.reflow_font();
        self.status = Some(format!("行距 {:.2}", line_ratio()));
        ui_save();
        cx.notify();
    }

    /// 语法标记：常显 ↔ 只显示光标所在段落
    fn toggle_markup_always(&mut self, cx: &mut Context<Self>) {
        let v = !markup_always();
        set_markup_always(v);
        // 标记占位影响断行宽度，得整体重排
        let Editor { layout, doc, .. } = &mut self.editor;
        layout.invalidate_all(doc.blocks.len());
        for d in self.tabs.iter_mut().flatten() {
            let Editor { layout, doc, .. } = &mut d.editor;
            layout.invalidate_all(doc.blocks.len());
        }
        self.status = Some(
            if v {
                "语法标记：常显"
            } else {
                "语法标记：跟随光标"
            }
            .to_string(),
        );
        ui_save();
        cx.notify();
    }

    /// 项目 ⇄ 大纲，选择记进 `ui.txt`
    pub(crate) fn set_nav_pane(&mut self, pane: u8, cx: &mut Context<Self>) {
        let pane = pane.min(1);
        if self.nav_pane == pane && self.nav_open {
            return;
        }
        self.nav_pane = pane;
        if pane == 0 {
            self.nav_nodes = self
                .project_root
                .as_ref()
                .map(|r| nav::scan(r))
                .unwrap_or_default();
            self.nav_open = true;
        } else {
            self.outline_scroll_rows = 0.0;
            self.nav_open = true;
        }
        persist::set_nav_pane(pane);
        persist::set_nav_open(true);
        ui_save();
        cx.notify();
    }

    /// 点大纲里的一行：把那一块顶滚到视口最上面
    pub(crate) fn jump_to_heading(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.editor.set_caret(idx, 0);
        // 大文档还在补排时，上面未排的块高度是 0，y_of 会把目标算到很前面
        self.editor.ensure_laid_out(idx);
        self.editor.scroll = self.editor.layout.y_of(idx);
        cx.notify();
    }

    /// 左栏开关（标题栏 ▤）
    pub(crate) fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        if self.nav_open {
            self.nav_open = false;
            persist::set_nav_open(false);
            ui_save();
            cx.notify();
            return;
        }
        self.nav_open = true;
        // 没有项目根时左栏只能显示大纲，直接停在大纲页
        if self.project_root.is_none() {
            self.nav_pane = 1;
            persist::set_nav_pane(1);
        }
        self.nav_nodes = self
            .project_root
            .as_ref()
            .map(|r| nav::scan(r))
            .unwrap_or_default();
        // 同上：布局落盘，下次启动照旧
        persist::set_nav_open(true);
        ui_save();
        cx.notify();
    }

    /// Ctrl+Shift+B：导出面板（把四种成书出口和发布入口摆在明面上）
    fn toggle_export_panel(
        &mut self,
        _: &ToggleExportPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_panel_open = !self.export_panel_open;
        if self.export_panel_open {
            self.menu_open = false;
            self.theme_menu = false;
            self.open_submenu = None;
            self.open_group = None;
        }
        cx.notify();
    }

    /// 顶部菜单项的统一分派：调用既有的动作方法，不复制编辑逻辑
    fn run_menu(&mut self, action: menu::MenuAction, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        self.open_submenu = None;
        self.open_group = None;
        match action {
            menu::MenuAction::NewTab => self.new_tab(window, cx),
            menu::MenuAction::OpenFile | menu::MenuAction::Import => {
                self.open_file(&OpenFile, window, cx)
            }
            menu::MenuAction::OpenRecent => self.toggle_recent(&ToggleRecent, window, cx),
            menu::MenuAction::Save => self.save(&Save, window, cx),
            menu::MenuAction::SaveAs => self.save_as(&SaveAs, window, cx),
            menu::MenuAction::History => self.open_history(window, cx),
            menu::MenuAction::RenameFile => self.open_rename(&RenameFile, window, cx),
            menu::MenuAction::CloseTab => self.close_tab(window, cx),
            menu::MenuAction::Exit => {
                if self.should_close(window, cx) {
                    window.remove_window();
                }
            }
            menu::MenuAction::Undo => self.undo(&Undo, window, cx),
            menu::MenuAction::Redo => self.redo(&Redo, window, cx),
            menu::MenuAction::Copy => self.copy(&Copy, window, cx),
            menu::MenuAction::Cut => self.cut(&Cut, window, cx),
            menu::MenuAction::Paste => self.paste(&Paste, window, cx),
            menu::MenuAction::PastePlain => self.paste_plain(&PastePlain, window, cx),
            menu::MenuAction::CopyMarkdown => self.copy_markdown(&CopyMarkdown, window, cx),
            menu::MenuAction::CopyHtml => self.copy_html(&CopyHtml, window, cx),
            menu::MenuAction::FocusMode => self.focus_mode(&FocusMode, window, cx),
            menu::MenuAction::Typewriter => self.typewriter(&Typewriter, window, cx),
            menu::MenuAction::ZenMode => self.zen_mode(&ZenMode, window, cx),
            menu::MenuAction::ReadOnly => self.toggle_read_only(&ToggleReadOnly, window, cx),
            menu::MenuAction::HeadingNumbers => {
                self.toggle_heading_numbers(&ToggleHeadingNumbers, window, cx)
            }
            menu::MenuAction::Fullscreen => self.fullscreen(&Fullscreen, window, cx),
            menu::MenuAction::Find => self.find(&Find, window, cx),
            menu::MenuAction::Replace => self.replace(&Replace, window, cx),
            menu::MenuAction::ProjectReplace => self.project_replace(&ProjectReplace, window, cx),
            menu::MenuAction::SelectAll => self.select_all(&SelectAll, window, cx),
            menu::MenuAction::Bold => self.toggle_bold(&ToggleBold, window, cx),
            menu::MenuAction::UploadImages => self.upload_images(cx),
            menu::MenuAction::AssetGc => {
                self.asset_gc_open = true;
            }
            menu::MenuAction::DiskDiff => {
                self.diff_view = None;
                self.disk_diff_open = true;
                cx.notify();
            }
            menu::MenuAction::BookCheck => {
                self.book_check_open = true;
                cx.notify();
            }
            menu::MenuAction::TransformUpper => {
                self.transform_text(markdocs_core::transform::Transform::Upper, cx)
            }
            menu::MenuAction::TransformLower => {
                self.transform_text(markdocs_core::transform::Transform::Lower, cx)
            }
            menu::MenuAction::TransformToFullWidth => {
                self.transform_text(markdocs_core::transform::Transform::FullWidth, cx)
            }
            menu::MenuAction::TransformToHalfWidth => {
                self.transform_text(markdocs_core::transform::Transform::HalfWidth, cx)
            }
            menu::MenuAction::TransformTrimSpaces => {
                self.transform_text(markdocs_core::transform::Transform::TrimSpaces, cx)
            }
            menu::MenuAction::TransformSortLines => {
                self.transform_text(markdocs_core::transform::Transform::SortLines, cx)
            }
            menu::MenuAction::InsertTable => self.insert_table(&InsertTable, window, cx),
            menu::MenuAction::TableRowAbove => self.table_row_above(&TableRowAbove, window, cx),
            menu::MenuAction::TableRowBelow => self.table_row_below(&TableRowBelow, window, cx),
            menu::MenuAction::TableRowDelete => self.table_row_delete(&TableRowDelete, window, cx),
            menu::MenuAction::TableColLeft => self.table_col_left(&TableColLeft, window, cx),
            menu::MenuAction::TableColRight => self.table_col_right(&TableColRight, window, cx),
            menu::MenuAction::TableColDelete => self.table_col_delete(&TableColDelete, window, cx),
            menu::MenuAction::ToggleBacklinks => {
                self.toggle_backlinks(&ToggleBacklinks, window, cx)
            }
            menu::MenuAction::ToggleOutline => self.toggle_outline(&ToggleOutline, window, cx),
            menu::MenuAction::ToggleSource => self.toggle_source(&ToggleSource, window, cx),
            menu::MenuAction::ToggleTheme => self.toggle_theme(&ToggleTheme, window, cx),
            menu::MenuAction::ZoomIn => self.zoom_in(&ZoomIn, window, cx),
            menu::MenuAction::ZoomOut => self.zoom_out(&ZoomOut, window, cx),
            menu::MenuAction::ZoomReset => self.zoom_reset(&ZoomReset, window, cx),
            menu::MenuAction::ExportDocHtml => {
                self.export_target(ExportJob::doc(ExportKind::Html), window, cx)
            }
            menu::MenuAction::ExportDocDocx => {
                self.export_target(ExportJob::doc(ExportKind::Docx), window, cx)
            }
            menu::MenuAction::ExportDocPdf => {
                self.export_target(ExportJob::doc(ExportKind::Pdf), window, cx)
            }
            menu::MenuAction::ExportBookHtml => {
                self.export_target(ExportJob::book(ExportKind::Html), window, cx)
            }
            menu::MenuAction::ExportBookDocx => {
                self.export_target(ExportJob::book(ExportKind::Docx), window, cx)
            }
            menu::MenuAction::ExportBookPdf => {
                self.export_target(ExportJob::book(ExportKind::Pdf), window, cx)
            }
            menu::MenuAction::ExportBookEpub => {
                self.export_target(ExportJob::book(ExportKind::Epub), window, cx)
            }
            menu::MenuAction::ExportBookSite => {
                self.export_target(ExportJob::book(ExportKind::Site), window, cx)
            }
        }
        cx.notify();
    }

    /// 整本书的打印版 HTML → PDF（不弹对话框，直接写 `path`）。
    ///
    /// 「导出 → PDF」和 `MARKDOCS_EXPORT_PDF` 钩子共用这一条管线：这里只做
    /// 「组装 book → 取打印版 HTML → 交给浏览器」，分页由打印样式表决定。
    fn export_pdf_to(&mut self, path: &std::path::Path) -> Result<u64, String> {
        let (book, notes) = book_export::build_book(
            self.project_root.as_deref(),
            &self.editor.doc,
            self.path.as_deref(),
            &self.export_title(),
        )?;
        let bundle =
            markdocs_core::export::build_bundle(markdocs_core::export::Target::Html, &book);
        let (_, html) = bundle
            .files
            .first()
            .ok_or_else(|| "导出没有生成任何文件".to_string())?;
        let bytes = pdf::html_to_pdf(html, path)?;
        if let Some(w) = notes.first() {
            self.status = Some(format!("导出提醒：{w}"));
        }
        Ok(bytes)
    }

    /// 导出入口：按范围取素材（当前文档 / 整个项目）→ 用户选位置 → 写盘。
    ///
    /// 组装与打包都在 core 纯函数里完成；这里只负责选路径和把结果写进状态栏。
    /// 导出产物绝不写回源 `.md`。
    fn export_target(&mut self, job: ExportJob, window: &mut Window, cx: &mut Context<Self>) {
        let built = match job.scope {
            ExportScope::Doc => Ok((
                book_export::book_from_doc(
                    &self.editor.doc,
                    self.path.as_deref(),
                    &self.export_title(),
                ),
                Vec::new(),
            )),
            ExportScope::Book => match self.project_root.clone() {
                Some(root) => book_export::book_from_project(&root),
                None => Err(
                    "当前文件不在项目里（找不到 .git 仓库，也没有 project.md），请用「导出当前文档」".to_string(),
                ),
            },
        };
        let (book, mut notes) = match built {
            Ok(v) => v,
            Err(e) => {
                self.status = Some(format!("导出失败：{e}"));
                cx.notify();
                return;
            }
        };
        let bundle = markdocs_core::export::build_bundle(job.target(), &book);
        for w in &bundle.warnings {
            if !notes.contains(w) {
                notes.push(w.clone());
            }
        }
        // 单篇默认落在文档所在目录；整书默认落在项目根
        let dir = match job.scope {
            ExportScope::Doc => self.base_dir.clone(),
            ExportScope::Book => self.project_root.clone(),
        }
        .or_else(|| self.project_root.clone())
        .or_else(|| self.base_dir.clone())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
        let suggested = job.suggested(&book);
        self.status = Some("选择导出位置…".to_string());
        cx.notify();

        if job.is_dir() {
            let prompt = "选择静态网站输出文件夹（生成后可直接部署）";
            let rx = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some(prompt.into()),
            });
            cx.spawn_in(window, async move |this, cx| {
                let picked = match rx.await {
                    Ok(Ok(Some(mut paths))) if !paths.is_empty() => paths.remove(0),
                    Ok(Ok(_)) => return,
                    Ok(Err(e)) => {
                        this.update_in(cx, |v, _, cx| {
                            v.status = Some(format!("导出失败：{e}"));
                            cx.notify();
                        })
                        .ok();
                        return;
                    }
                    Err(_) => return,
                };
                let result = book_export::write_bundle_to_dir(&picked, &bundle);
                this.update_in(cx, |v, _, cx| {
                    v.status = Some(match result {
                        Ok(n) => {
                            let mut s =
                                format!("{} → {}（{n} 个文件）", job.ok_verb(), picked.display());
                            if let Some(w) = notes.first() {
                                s.push_str(&format!("（{} 处提醒：{w}）", notes.len()));
                            }
                            s
                        }
                        Err(e) => format!("导出失败：{e}"),
                    });
                    cx.notify();
                })
                .ok();
            })
            .detach();
        } else {
            let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
            cx.spawn_in(window, async move |this, cx| {
                let picked = match rx.await {
                    Ok(Ok(p)) => p,
                    Ok(Err(e)) => {
                        this.update_in(cx, |v, _, cx| {
                            v.status = Some(format!("导出失败：{e}"));
                            cx.notify();
                        })
                        .ok();
                        return;
                    }
                    Err(_) => return,
                };
                let Some(path) = picked else { return };
                // Ok 里带的是附加说明（PDF 会回填体积），Errs 是给人看的原因
                let result: Result<String, String> = match bundle.files.first() {
                    None => Err("导出没有生成任何文件".to_string()),
                    Some((_, data)) => match job.kind {
                        // PDF 不是「写文件」：把打印版 HTML 交给系统浏览器 headless 打出来
                        ExportKind::Pdf => match pdf::html_to_pdf(data, &path) {
                            Ok(size) => Ok(format!("{:.1} MB", size as f64 / (1024.0 * 1024.0))),
                            Err(e) => {
                                // 退回到旧行为：同名存一份打印页，至少还能手动打印
                                let fallback = path.with_extension("html");
                                match std::fs::write(&fallback, data) {
                                    Ok(_) => Err(format!(
                                        "{e}；已改存打印页 {}，可用浏览器打印成 PDF",
                                        fallback.display()
                                    )),
                                    Err(_) => Err(e),
                                }
                            }
                        },
                        _ => std::fs::write(&path, data)
                            .map(|_| String::new())
                            .map_err(|e| format!("写入失败：{e}")),
                    },
                };
                this.update_in(cx, |v, _, cx| {
                    v.status = Some(match result {
                        Ok(extra) => {
                            let mut s = format!("{} → {}", job.ok_verb(), path.display());
                            if !extra.is_empty() {
                                s.push_str(&format!("（{extra}）"));
                            }
                            if let Some(w) = notes.first() {
                                s.push_str(&format!("（{} 处提醒：{w}）", notes.len()));
                            }
                            s
                        }
                        Err(e) => format!("导出失败：{e}"),
                    });
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// 大纲行：所有标题块的 (块序号, 级别, 文本)。有过滤词时只留匹配的行
    fn outline_rows(&self) -> Vec<(usize, u8, String)> {
        let needle = self.outline_filter.trim().to_lowercase();
        self.editor
            .doc
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| match b.kind {
                BlockKind::Heading(l) => Some((i, l, b.text.clone())),
                _ => None,
            })
            .filter(|(_, _, text)| outline_matches(text, &needle))
            .collect()
    }

    fn delete_forward(&mut self, _: &DeleteForward, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_right(false);
        self.editor.backspace();
        cx.notify();
    }

    fn newline(&mut self, _: &InsertNewline, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.backlinks_open {
            self.open_backlink(window, cx);
            return;
        }
        if self.cmd.open {
            if let Some(id) = self.cmd.selected() {
                self.run_command(id, window, cx);
            } else {
                self.cmd.close();
                cx.notify();
            }
            return;
        }
        if self.palette.open {
            if let Some(p) = self.palette.cur_path() {
                self.palette.close();
                self.open_path(&p, window, cx);
            } else {
                self.palette.close();
                cx.notify();
            }
            return;
        }
        if self.projfind.project && self.projfind.plan.is_some() {
            self.projfind.toggle_cur();
            cx.notify();
            return;
        }
        if self.replace_open && self.replace_focus == 1 {
            self.replace_current();
            cx.notify();
            return;
        }
        if self.search_open {
            self.find_next();
            cx.notify();
            return;
        }
        self.editor.enter();
        cx.notify();
    }

    fn left(&mut self, _: &MoveLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_left(false);
        cx.notify();
    }
    fn right(&mut self, _: &MoveRight, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_right(false);
        cx.notify();
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_left(true);
        cx.notify();
    }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_right(true);
        cx.notify();
    }
    fn up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.projfind.project && self.projfind.plan.is_some() {
            self.projfind.move_by(-1);
            cx.notify();
            return;
        }
        if self.cmd.open {
            self.cmd.prev();
            cx.notify();
            return;
        }
        if self.palette.open {
            self.palette.prev();
            cx.notify();
            return;
        }
        if self.palette.backlinks_open {
            self.palette.backlink_prev();
            cx.notify();
            return;
        }
        self.editor.move_vertical(-1, false);
        cx.notify();
    }
    fn down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.projfind.project && self.projfind.plan.is_some() {
            self.projfind.move_by(1);
            cx.notify();
            return;
        }
        if self.cmd.open {
            self.cmd.next();
            cx.notify();
            return;
        }
        if self.palette.open {
            self.palette.next();
            cx.notify();
            return;
        }
        if self.palette.backlinks_open {
            self.palette.backlink_next();
            cx.notify();
            return;
        }
        self.editor.move_vertical(1, false);
        cx.notify();
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.anchor = Some(markdocs_core::Caret { block: 0, byte: 0 });
        let last = self.editor.doc.blocks.len() - 1;
        self.editor.caret = markdocs_core::Caret {
            block: last,
            byte: self.editor.doc.blocks[last].text.len(),
        };
        cx.notify();
    }
    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.undo();
        cx.notify();
    }
    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.redo();
        cx.notify();
    }
    fn toggle_bold(&mut self, _: &ToggleBold, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.toggle_style(|s| MdStyle { bold: !s.bold, ..s });
        cx.notify();
    }

    // ---------- 剪贴板 ----------
    //
    // gpui 0.3.0 的 Windows 后端不派发 Ctrl+C/X/V（`EntityInputHandler` 里根本没有
    // 这条路径），所以复制粘贴得由我们自己绑键、自己读写剪贴板。语义对齐 Typora：
    // 默认复制出去的是 Markdown 原文 + 一份 HTML 味道（粘进 Word 保留粗体标题），
    // 默认粘贴优先认 HTML（从网页粘进来能认出标题、列表、链接）。

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let md = self.editor.copy_markdown();
        if md.is_empty() {
            return;
        }
        let html = self.editor.copy_html();
        clipboard::write(
            cx,
            &md,
            if html.is_empty() {
                None
            } else {
                Some(html.as_str())
            },
        );
        self.status = Some(i18n::t("st.copied").to_string());
        cx.notify();
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if self.editor.selection_range().is_none() {
            return;
        }
        let md = self.editor.copy_markdown();
        let html = self.editor.copy_html();
        clipboard::write(
            cx,
            &md,
            if html.is_empty() {
                None
            } else {
                Some(html.as_str())
            },
        );
        self.editor.insert_text("");
        self.editor.reveal_caret();
        self.status = Some(i18n::t("st.cut").to_string());
        cx.notify();
    }

    fn copy_markdown(&mut self, _: &CopyMarkdown, _: &mut Window, cx: &mut Context<Self>) {
        let md = self.editor.copy_markdown();
        if md.is_empty() {
            return;
        }
        clipboard::write_text(cx, &md);
        self.status = Some(i18n::t("st.copied_md").to_string());
        cx.notify();
    }

    fn copy_html(&mut self, _: &CopyHtml, _: &mut Window, cx: &mut Context<Self>) {
        let html = self.editor.copy_html();
        if html.is_empty() {
            return;
        }
        // CF_HTML 要求同时有纯文本兜底：这里拿 Markdown 原文当纯文本味道
        let md = self.editor.copy_markdown();
        clipboard::write(cx, &md, Some(html.as_str()));
        self.status = Some(i18n::t("st.copied_html").to_string());
        cx.notify();
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let p = clipboard::read(cx);
        if p.is_empty() {
            return;
        }
        if p.text.trim().is_empty() {
            if let Some((ext, bytes)) = p.image {
                self.paste_image(ext, bytes, cx);
                return;
            }
        }
        if let Some(html) = p.html {
            if !html.trim().is_empty() && looks_like_markup(&html) {
                let stem = self
                    .path
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let md = markdocs_core::import::html_to_md(&html, &stem);
                if !md.trim().is_empty() {
                    self.insert_plain(&md, cx);
                    return;
                }
            }
        }
        if !p.text.is_empty() {
            self.insert_plain(&p.text, cx);
        }
    }

    fn paste_plain(&mut self, _: &PastePlain, _: &mut Window, cx: &mut Context<Self>) {
        let p = clipboard::read(cx);
        if p.text.is_empty() {
            if let Some((ext, bytes)) = p.image {
                self.paste_image(ext, bytes, cx);
            }
            return;
        }
        self.insert_plain(&p.text, cx);
    }

    /// 把一段文本按「换行分段」插进文档（和输入法上屏走同一条路）。
    fn insert_plain(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.outline_filter_on {
            let t: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
            self.outline_filter.push_str(&t);
            self.outline_scroll_rows = 0.0;
            cx.notify();
            return;
        }
        if self.cmd.open {
            let t: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
            if !t.is_empty() {
                self.cmd.push(&t);
            }
            cx.notify();
            return;
        }
        if self.palette.open {
            let t: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
            if !t.is_empty() {
                self.palette.push(&t);
            }
            cx.notify();
            return;
        }
        if self.search_open {
            let t: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
            if self.replace_open && self.replace_focus == 1 {
                self.replace_with.push_str(&t);
            } else {
                self.search_query.push_str(&t);
                self.refind();
            }
            cx.notify();
            return;
        }
        self.editor.composition = None;
        // 多行粘贴走 `paste_lines`：粘进来的每一行就是一个新段落，
        // 不会被续成 `- ` / `1. ` / `> `（粘一份清单进来还是原样清单）
        self.editor.paste_lines(text);
        self.editor.reveal_caret();
        cx.notify();
    }

    /// 粘贴图片：落到 `<文档名>.assets/`，正文里插相对路径。
    fn paste_image(&mut self, ext: String, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let Some(doc) = self.path.clone() else {
            self.status = Some(i18n::t("st.paste_img_unsaved").to_string());
            cx.notify();
            return;
        };
        let stem = doc
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "doc".to_string());
        let dir_name = format!("{stem}.assets");
        let dir = doc.parent().map(|d| d.join(&dir_name)).unwrap_or_default();
        if std::fs::create_dir_all(&dir).is_err() {
            self.status = Some(i18n::t("st.paste_img_failed").to_string());
            cx.notify();
            return;
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let name = format!("pasted-{stamp}.{ext}");
        // BMP（截图走 DIB 转过来的）统一转成 PNG 再存：资源目录里别留 BMP
        let data = if ext == "bmp" {
            ::image::load_from_memory_with_format(&bytes, ::image::ImageFormat::Bmp)
                .ok()
                .and_then(|img| {
                    let mut buf = Vec::new();
                    img.write_to(
                        &mut std::io::Cursor::new(&mut buf),
                        ::image::ImageFormat::Png,
                    )
                    .ok()
                    .map(|_| buf)
                })
                .unwrap_or(bytes)
        } else {
            bytes
        };
        let final_ext = if data.first() == Some(&0x89) {
            "png"
        } else {
            &ext
        };
        let name = if final_ext == ext {
            name
        } else {
            format!("pasted-{stamp}.{final_ext}")
        };
        if std::fs::write(dir.join(&name), &data).is_err() {
            self.status = Some(i18n::t("st.paste_img_failed").to_string());
            cx.notify();
            return;
        }
        self.editor.insert_text(&format!("![]({dir_name}/{name})"));
        self.editor.reveal_caret();
        self.status = Some(i18n::t("st.paste_img_ok").to_string());
        cx.notify();
    }

    // ---------- 格式与选区 ----------

    fn toggle_italic(&mut self, _: &ToggleItalic, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.toggle_style(|s| MdStyle {
            italic: !s.italic,
            ..s
        });
        cx.notify();
    }

    fn toggle_inline_code(&mut self, _: &ToggleInlineCode, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.toggle_style(|s| MdStyle { code: !s.code, ..s });
        cx.notify();
    }

    fn toggle_strike(&mut self, _: &ToggleStrike, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.toggle_style(|s| MdStyle {
            strike: !s.strike,
            ..s
        });
        cx.notify();
    }

    fn insert_link(&mut self, _: &InsertLink, _: &mut Window, cx: &mut Context<Self>) {
        if self.editor.link_selection() {
            cx.notify();
        }
    }

    fn heading_level(&mut self, level: Option<u8>, cx: &mut Context<Self>) {
        self.editor.set_heading(level);
        cx.notify();
    }

    fn heading_up(&mut self, _: &HeadingUp, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.shift_heading(1);
        cx.notify();
    }

    fn h1(&mut self, _: &Heading1, _: &mut Window, cx: &mut Context<Self>) {
        self.heading_level(Some(1), cx);
    }

    fn h2(&mut self, _: &Heading2, _: &mut Window, cx: &mut Context<Self>) {
        self.heading_level(Some(2), cx);
    }

    fn h3(&mut self, _: &Heading3, _: &mut Window, cx: &mut Context<Self>) {
        self.heading_level(Some(3), cx);
    }

    fn h4(&mut self, _: &Heading4, _: &mut Window, cx: &mut Context<Self>) {
        self.heading_level(Some(4), cx);
    }

    fn h5(&mut self, _: &Heading5, _: &mut Window, cx: &mut Context<Self>) {
        self.heading_level(Some(5), cx);
    }

    fn h6(&mut self, _: &Heading6, _: &mut Window, cx: &mut Context<Self>) {
        self.heading_level(Some(6), cx);
    }

    fn paragraph(&mut self, _: &Paragraph, _: &mut Window, cx: &mut Context<Self>) {
        self.heading_level(None, cx);
    }

    fn heading_down(&mut self, _: &HeadingDown, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.shift_heading(-1);
        cx.notify();
    }

    fn clear_format(&mut self, _: &ClearFormat, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.clear_style();
        cx.notify();
    }

    fn set_block(&mut self, kind: BlockKind, cx: &mut Context<Self>) {
        self.editor.set_kind(kind);
        cx.notify();
    }

    fn block_quote(&mut self, _: &BlockQuote, _: &mut Window, cx: &mut Context<Self>) {
        self.set_block(BlockKind::Quote, cx);
    }

    fn block_bullet(&mut self, _: &BlockBullet, _: &mut Window, cx: &mut Context<Self>) {
        self.set_block(BlockKind::Bullet, cx);
    }

    fn block_ordered(&mut self, _: &BlockOrdered, _: &mut Window, cx: &mut Context<Self>) {
        self.set_block(BlockKind::Ordered(1), cx);
    }

    fn block_task(&mut self, _: &BlockTask, _: &mut Window, cx: &mut Context<Self>) {
        self.set_block(BlockKind::Task(false), cx);
    }

    fn insert_code_block(&mut self, _: &InsertCodeBlock, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.insert_code_block();
        cx.notify();
    }

    fn insert_divider(&mut self, _: &InsertDivider, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.insert_divider();
        cx.notify();
    }

    /// Ctrl+D：光标处无选区就先选词；已经有选区就选下一处同词、上一处留作副选区
    fn select_word(&mut self, _: &SelectWord, _: &mut Window, cx: &mut Context<Self>) {
        if self.editor.selection_range().is_some() {
            self.editor.select_next_occurrence();
        } else {
            self.editor.select_word();
        }
        cx.notify();
    }

    fn select_line(&mut self, _: &SelectLine, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.select_line();
        cx.notify();
    }

    fn select_style(&mut self, _: &SelectStyle, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.select_style_range();
        cx.notify();
    }

    fn select_paragraph(&mut self, _: &SelectParagraph, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.select_paragraph();
        cx.notify();
    }

    fn move_block_up(&mut self, _: &MoveBlockUp, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_block(-1);
        cx.notify();
    }

    fn move_block_down(&mut self, _: &MoveBlockDown, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_block(1);
        cx.notify();
    }

    fn move_section_up(&mut self, _: &MoveSectionUp, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.move_section(-1) {
            self.status = Some("已经是第一个小节".to_string());
        }
        cx.notify();
    }

    fn move_section_down(&mut self, _: &MoveSectionDown, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.move_section(1) {
            self.status = Some("已经是最后一个小节".to_string());
        }
        cx.notify();
    }

    // ---------- 写作模式 ----------

    fn focus_mode(&mut self, _: &FocusMode, _: &mut Window, cx: &mut Context<Self>) {
        let on = !persist::focus_mode();
        persist::set_focus_mode(on);
        persist::ui_save();
        self.status = Some(i18n::t(if on { "st.focus_on" } else { "st.focus_off" }).to_string());
        cx.notify();
    }

    fn typewriter(&mut self, _: &Typewriter, _: &mut Window, cx: &mut Context<Self>) {
        let on = !persist::typewriter();
        persist::set_typewriter(on);
        persist::ui_save();
        if on {
            self.center_caret();
        }
        cx.notify();
    }

    fn zen_mode(&mut self, _: &ZenMode, _: &mut Window, cx: &mut Context<Self>) {
        let on = !persist::zen();
        persist::set_zen(on);
        persist::ui_save();
        self.status = Some(i18n::t(if on { "st.zen_on" } else { "st.zen_off" }).to_string());
        cx.notify();
    }

    /// 标题自动编号：编号是显示层装饰，`.md` 一个字都不写。
    /// 开关只调编号栏宽度，排版层按新宽度重排一次。
    fn toggle_heading_numbers(
        &mut self,
        _: &ToggleHeadingNumbers,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = !persist::heading_numbers();
        persist::set_heading_numbers(on);
        persist::ui_save();
        self.apply_heading_numbers();
        self.status = Some(
            i18n::t(if on {
                "st.headnum_on"
            } else {
                "st.headnum_off"
            })
            .to_string(),
        );
        cx.notify();
    }

    /// 编号栏宽度跟着最长编号走：编号是 `1.2.3` 这样的短串，宽度变了就重排。
    fn apply_heading_numbers(&mut self) {
        let want = heading_gutter_of(&self.editor);
        let mut m = self.editor.metrics().clone();
        if (m.heading_gutter - want).abs() > 0.5 {
            m.heading_gutter = want;
            self.editor.set_metrics(m);
        }
    }

    /// 只读：闸在 `Editor` 里（二十多个编辑入口一处不漏），这里只切标志。
    /// 不落盘也不跨标签——换文档就是一扇新门，别让人忘了自己还在只读里。
    fn toggle_read_only(&mut self, _: &ToggleReadOnly, _: &mut Window, cx: &mut Context<Self>) {
        let on = !self.editor.read_only;
        self.editor.read_only = on;
        if on {
            // 组合中的拼音丢掉，别让一串悬空输入留在只读文档上
            self.editor.composition = None;
            // 只读是「看成稿」：光标块的显形标记也收起来
            self.editor.settle_idle(std::time::Duration::ZERO);
        }
        self.status = Some(
            i18n::t(if on {
                "st.readonly_on"
            } else {
                "st.readonly_off"
            })
            .to_string(),
        );
        cx.notify();
    }

    fn fullscreen(&mut self, _: &Fullscreen, window: &mut Window, cx: &mut Context<Self>) {
        window.toggle_fullscreen();
        cx.notify();
    }

    /// 打字机模式：把光标所在行滚到视口正中。
    fn center_caret(&mut self) {
        let idx = self.editor.caret.block;
        self.editor.ensure_laid_out(idx);
        let y = self.editor.layout.y_of(idx) as f32;
        let h = self.editor.layout.height_of(idx) as f32;
        let target = (y + h / 2.0) as f64 - self.editor.viewport_height / 2.0;
        let max = (self.editor.layout.total_height() - self.editor.viewport_height).max(0.0);
        self.editor.scroll = target.clamp(0.0, max);
    }

    /// Ctrl+S：按 MarkDocs 的文档模型重新序列化回 .md。
    /// 未编辑过的块带 `source`，会原样写回，用户自己的缩进、列表符号不会被改写。
    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        // 还没有路径（未命名文档）时，Ctrl+S 等价于「另存为」，别偷偷写到当前目录
        let path = match self.path.clone() {
            Some(p) => p,
            None => {
                self.save_as(&SaveAs, window, cx);
                return;
            }
        };
        // 大文档写盘丢后台，界面立刻回到可交互；小文档同步写，状态栏当场就是结果
        let md = self.editor.document_text();
        if self.should_write_behind(&md) {
            self.save_behind(path, md, window, cx);
        } else {
            self.persist(path, md);
        }
        cx.notify();
    }
    /// 写盘的唯一出口：手动保存、自动保存、另存为共用，避免两条路径分叉。
    /// `sync_tree` 只给手动保存开——自动保存每 1.5 秒跑一次，不该每帧重扫项目树。
    ///
    /// 盘上内容和 `disk_text` 对得上时只补改动区间（见 `markdocs_core::store`）；
    /// 另存为、或被外部改过之后覆盖写，基准已失效，只能整份写。
    fn write_disk(
        &mut self,
        path: &std::path::Path,
        md: &str,
        sync_tree: bool,
    ) -> std::io::Result<()> {
        let stale = self.confirm_overwrite || self.path.as_deref() != Some(path);
        let old = if stale {
            None
        } else {
            self.disk_text.as_deref()
        };
        markdocs_core::store::write(path, old, md)?;
        self.finish_save(path, md, sync_tree);
        Ok(())
    }

    /// 写盘成功后的收尾：脏标记、历史快照、图片缓存、最近列表、项目树。
    /// 同步写和后台写共用这一段，否则两边会慢慢长成两套行为。
    fn finish_save(&mut self, path: &std::path::Path, md: &str, sync_tree: bool) {
        self.saved_rev = self.editor.revision;
        self.disk_text = Some(md.to_owned());
        history::snapshot(path, md);
        self.base_dir = path.parent().map(|d| d.to_path_buf());
        self.images.clear();
        self.image_pending.clear();
        self.confirm_overwrite = false;
        self.disk_seen = mtime_of(path).map(|m| (path.to_path_buf(), m));
        drafts::clear(path);
        self.draft_last = None;
        recent_touch(&mut self.recent, path);
        self.path = Some(path.to_path_buf());
        if sync_tree {
            self.sync_project();
        }
    }

    /// 文件被外部编辑器/网盘改过就只提示、不写，第二次按保存才覆盖。
    /// 二选一是刻意的——自动合并会两边都毁。返回 true 表示这次别写。
    fn external_change_blocks(&mut self, path: &std::path::Path) -> bool {
        if self.path.as_deref() != Some(path) {
            return false;
        }
        if let (Some((seen_path, seen_at)), Some(now)) = (self.disk_seen.as_ref(), mtime_of(path)) {
            if seen_path == path && *seen_at != now && !self.confirm_overwrite {
                self.confirm_overwrite = true;
                self.status = Some("文件已被外部修改 · 再按一次 Ctrl+S 覆盖，Esc 取消".to_string());
                return true;
            }
        }
        false
    }

    /// 序列化并写盘。成功时把 `saved_rev` 追上当前版本，脏标记自己就消失了。
    fn save_to(&mut self, path: std::path::PathBuf) -> bool {
        let md = self.editor.document_text();
        self.persist(path, md)
    }

    /// 已经序列化好的文本直接写（Ctrl+S 刚量过尺寸，不用再序列化一遍）
    fn persist(&mut self, path: std::path::PathBuf, md: String) -> bool {
        if self.external_change_blocks(&path) {
            return false;
        }
        match self.write_disk(&path, &md, true) {
            Ok(_) => {
                self.auto = AutoSave {
                    state: AutoState::Saved,
                    seen: None,
                    at: Some(std::time::Instant::now()),
                    error: None,
                };
                self.history_preview = false;
                self.status = Some(format!("已保存 → {}", path.display()));
                true
            }
            Err(e) => {
                self.status = Some(format!("保存失败{} · Ctrl+S 重试", io_error_detail(&e)));
                false
            }
        }
    }

    /// 大文档：序列化仍在 UI 线程（编辑器整篇驻留，这一步搬不走），
    /// 写盘与历史快照丢后台——100 MB 整份写要几百毫秒，卡在 UI 上就是一次白屏。
    fn save_behind(
        &mut self,
        path: std::path::PathBuf,
        md: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.external_change_blocks(&path) {
            return;
        }
        let rev = self.editor.revision;
        let old = self.disk_text.take();
        let mb = md.len() as f64 / (1024.0 * 1024.0);
        let done_path = path.clone();
        self.status = Some(format!("正在后台保存 {mb:.1} MB…"));
        cx.spawn_in(window, async move |this, cx| {
            let (res, md) = cx
                .background_executor()
                .spawn(async move {
                    let res = markdocs_core::store::write(&path, old.as_deref(), &md);
                    if res.is_ok() {
                        history::snapshot(&path, &md);
                    }
                    (res, md)
                })
                .await;
            this.update_in(cx, move |v, _, cx| {
                match res {
                    Ok(_) => {
                        v.saved_rev = rev;
                        v.disk_text = Some(md);
                        v.confirm_overwrite = false;
                        v.disk_seen = mtime_of(&done_path).map(|m| (done_path.clone(), m));
                        v.drafts_clear(&done_path);
                        v.auto = AutoSave {
                            state: AutoState::Saved,
                            seen: None,
                            at: Some(std::time::Instant::now()),
                            error: None,
                        };
                        v.status = Some(format!("已保存 → {}", done_path.display()));
                    }
                    Err(e) => {
                        v.auto.state = AutoState::Error;
                        v.auto.error = Some(io_error_detail(&e));
                        v.status = Some(format!("保存失败{} · Ctrl+S 重试", io_error_detail(&e)));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 后台保存收尾要和同步路径同口径，这里只重复那两行本地状态
    fn drafts_clear(&mut self, path: &std::path::Path) {
        drafts::clear(path);
        self.draft_last = None;
        recent_touch(&mut self.recent, path);
    }

    /// 超过这个长度就走后台写。8 MB 的整份写已经在 10~50 ms 量级，
    /// 再往上就肉眼可见地卡一下
    fn should_write_behind(&self, md: &str) -> bool {
        md.len() > 8 * 1024 * 1024
    }

    /// 脏内容写一份崩溃草稿。节流规则：同一 revision 不写、两版之间至少 3 秒。
    ///
    /// 放在每帧的入口调用：只在真的改过之后才会走到序列化，正常浏览零开销。
    fn maybe_write_draft(&mut self) {
        if self.history_preview {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        if self.editor.revision == self.saved_rev {
            return;
        }
        let rev = self.editor.revision;
        if let Some((last_rev, at)) = self.draft_last {
            if last_rev == rev || at.elapsed().as_secs() < 3 {
                return;
            }
        }
        let md = self.editor.document_text();
        drafts::put(&path, &md);
        self.draft_last = Some((rev, std::time::Instant::now()));
    }

    /// 自动保存：脏了且停手 [`AUTO_IDLE`] 就写回磁盘，顺手留一份历史快照。
    ///
    /// 磁盘被外部改过就停在 `Conflict` 不动手；历史预览态整段跳过，
    /// 避免把用户还没决定恢复的旧快照自动写回当前文档。
    fn maybe_autosave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history_preview {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        if self.editor.revision == self.saved_rev {
            if !matches!(
                self.auto.state,
                AutoState::Clean | AutoState::Conflict | AutoState::Error
            ) {
                self.auto.state = AutoState::Clean;
            }
            return;
        }
        let rev = self.editor.revision;
        let now = std::time::Instant::now();
        match self.auto.seen {
            Some((seen_rev, at)) if seen_rev == rev => {
                if now.duration_since(at) < AUTO_IDLE {
                    return;
                }
            }
            _ => {
                self.auto.seen = Some((rev, now));
                self.auto.state = AutoState::Waiting;
                return;
            }
        }
        if let (Some((seen_path, seen_at)), Some(now_at)) =
            (self.disk_seen.as_ref(), mtime_of(&path))
        {
            if seen_path == &path && *seen_at != now_at {
                self.auto.state = AutoState::Conflict;
                return;
            }
        }
        let md = self.editor.document_text();
        // 大文档自动保存也别堵 UI 线程：丢后台，写完再回填状态
        if self.should_write_behind(&md) {
            self.auto.state = AutoState::Waiting;
            self.auto.seen = None;
            self.save_behind(path, md, window, cx);
            return;
        }
        if let Err(e) = self.write_disk(&path, &md, false) {
            self.auto.state = AutoState::Error;
            self.auto.error = Some(io_error_detail(&e));
            return;
        }
        self.auto.state = AutoState::Saved;
        self.auto.error = None;
        self.auto.at = Some(now);
        self.auto.seen = None;
    }

    /// Ctrl+Shift+S：换一个路径写，写成功后当前文档就指向新文件。
    fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self
            .base_dir
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let suggested = self
            .path
            .as_ref()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
        let rx = cx.prompt_for_new_path(&dir, suggested.as_deref().or(Some("untitled.md")));
        cx.spawn_in(window, async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(p)) => p,
                Ok(Err(e)) => {
                    this.update_in(cx, |v, _, cx| {
                        v.status = Some(format!("另存为失败：{e}"));
                        cx.notify();
                    })
                    .ok();
                    return;
                }
                Err(_) => return,
            };
            if let Some(path) = picked {
                this.update_in(cx, |v, window, cx| {
                    let saved = v.save_to(path);
                    if saved && v.close_after_save_as {
                        v.close_after_save_as = false;
                        if v.save_background_tabs() {
                            v.force_close = true;
                            persist::remember_window(window);
                            persist::ui_save();
                            window.remove_window();
                            return;
                        }
                    }
                    v.close_after_save_as = false;
                    cx.notify();
                })
                .ok();
            } else {
                // 用户在另存为里取消了：别再挂着「存完就关」
                this.update_in(cx, |v, _, cx| {
                    v.close_after_save_as = false;
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Ctrl+O：换成另一个文件。脏文档先走一遍确认，避免手滑丢改动。
    fn open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("打开 Markdown / Word / PDF / HTML".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(mut paths))) if !paths.is_empty() => paths.remove(0),
                Ok(Ok(_)) => return,
                Ok(Err(e)) => {
                    this.update_in(cx, |v, _, cx| {
                        v.status = Some(format!("打开失败：{e}"));
                        cx.notify();
                    })
                    .ok();
                    return;
                }
                Err(_) => return,
            };
            this.update_in(cx, |v, window, cx| v.request_open(picked, window, cx))
                .ok();
        })
        .detach();
    }

    /// 打开前先看当前文档脏不脏：脏了先问「存 / 丢 / 取消」，不脏就直接开。
    fn request_open(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_dirty() {
            self.open_path(&path, window, cx);
            return;
        }
        self.pending_open = Some(path);
        self.open_confirm = true;
        cx.notify();
    }

    fn open_confirm_message(&self) -> String {
        let from = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| i18n::t("doc.untitled").to_string());
        let to = self
            .pending_open
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        i18n::fill_vars(i18n::t("openconfirm.body"), &[("from", &from), ("to", &to)])
    }

    /// 存完再打开目标文件
    pub(crate) fn open_confirm_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            // 没有路径就存不了，退回上一步让用户自己另存为
            self.open_confirm_cancel(window, cx);
            self.status = Some("当前文档还没保存过，先另存为再打开别的文件".to_string());
            return;
        };
        if !self.save_to(path) {
            self.open_confirm = false;
            cx.notify();
            return;
        }
        if !self.save_background_tabs() {
            self.open_confirm = false;
            cx.notify();
            return;
        }
        self.open_confirm_take_and_open(window, cx);
    }

    pub(crate) fn open_confirm_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_confirm = false;
        let Some(target) = self.pending_open.take() else {
            cx.notify();
            return;
        };
        self.open_path_inner(&target, true, window, cx);
    }

    pub(crate) fn open_confirm_cancel(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_confirm = false;
        self.pending_open = None;
        cx.notify();
    }

    fn open_confirm_take_and_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_confirm = false;
        let Some(target) = self.pending_open.take() else {
            cx.notify();
            return;
        };
        self.open_path_inner(&target, true, window, cx);
    }

    /// 真正把某个路径读进编辑器。打开文件、最近列表、拖拽三条入口共用这一段。
    fn open_path(&mut self, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        self.open_path_inner(path, false, window, cx)
    }

    fn open_path_inner(
        &mut self,
        path: &std::path::Path,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !force && self.is_dirty() {
            self.status = Some("有未保存改动：先 Ctrl+S 或关窗时选择放弃再打开".to_string());
            self.show_recent = false;
            cx.notify();
            return;
        }
        use markdocs_core::import::SourceKind;
        let kind = SourceKind::of_path(path);
        // 打开门限：几十 MB 的 .md 进来就是几秒白屏，先按大小分档
        if kind == SourceKind::Markdown {
            let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            match markdocs_core::limits::open_gate(bytes) {
                markdocs_core::limits::OpenGate::Refuse => {
                    self.status = Some(format!(
                        "{} MB 超过可编辑上限（{} MB），没有打开；请拆分后再编辑",
                        bytes / (1024 * 1024),
                        markdocs_core::limits::REFUSE_BYTES / (1024 * 1024)
                    ));
                    cx.notify();
                    return;
                }
                markdocs_core::limits::OpenGate::Warn => {
                    self.status = Some(format!(
                        "文档 {} MB，打开与保存都会慢，建议拆分",
                        bytes / (1024 * 1024)
                    ));
                }
                markdocs_core::limits::OpenGate::Ok => {}
            }
        }
        // Word / PDF / HTML 先转成 Markdown 再进编辑器；落盘目标换成同名的 .md
        let (source, picked, note, assets) = match load_source(path) {
            Ok(v) => v,
            Err(e) => {
                self.status = Some(e);
                cx.notify();
                return;
            }
        };
        let asset_note = write_assets(&picked, &assets);
        let base_dir = picked.parent().map(|d| d.to_path_buf());
        let editor = build_editor(window, &source, base_dir.as_deref(), Some(picked.as_path()));
        // 原样打开的 .md 才拿盘上内容当区间写基准；导入转换出来的新文档一律整份写
        let disk_text = if kind == SourceKind::Markdown {
            std::fs::read_to_string(&picked).ok()
        } else {
            None
        };
        let new_doc = Doc {
            editor,
            path: Some(picked.clone()),
            saved_rev: 0,
            base_dir,
            disk_text,
        };
        // 当前这份已经是「有路径的文档」→ 新开一个标签，别把它顶掉（Typora 的打开也是新标签）
        let into_new_tab = self.path.is_some();
        if into_new_tab {
            let current = self.swap_active(new_doc);
            self.tabs[self.active_tab] = Some(current);
            self.tabs.push(None);
            self.active_tab = self.tabs.len() - 1;
        } else {
            self.editor = new_doc.editor;
            self.path = new_doc.path;
            self.base_dir = new_doc.base_dir;
            self.disk_text = new_doc.disk_text;
            self.images.clear();
            self.image_pending.clear();
        }
        // 导入来的文档在硬盘上还不存在，要先当成「有未保存改动」，
        // 否则标签不显示 ● 、关窗也不提醒
        self.saved_rev = if kind == SourceKind::Markdown {
            self.editor.revision
        } else {
            0
        };
        self.disk_seen = mtime_of(&picked).map(|m| (picked.clone(), m));
        self.confirm_overwrite = false;
        self.history_preview = false;
        self.auto = AutoSave::default();
        self.title_cache.clear();
        self.status = if note.is_empty() {
            None
        } else {
            let name = picked
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            Some(format!("{note}{asset_note}：按 Ctrl+S 保存为 {name}"))
        };
        self.show_recent = false;
        self.palette.close();
        // 换到别的项目根才重扫，同一目录内开新文件不动索引
        self.palette.sync_doc(&picked);
        self.sync_project();
        self.search_open = false;
        self.search_hits.clear();
        self.search_query.clear();
        self.replace_open = false;
        self.replace_with.clear();
        self.replace_focus = 0;
        self.last_caret = None;
        // 最近列表记的是来源文件：点它等于再做一次导入
        recent_touch(&mut self.recent, path);
        self.save_session();
        cx.notify();
    }

    /// 由平台在关窗时回调：返回 false 表示先别关。
    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.force_close || !self.any_dirty() {
            persist::remember_window(window);
            persist::ui_save();
            self.close_settings_window(cx);
            return true;
        }
        self.pending_close = true;
        cx.notify();
        false
    }

    /// 确认层「保存并关闭」：先落盘，写成功才真的关。
    pub(crate) fn close_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 还没路径就没法直接关，转去另存为；存完再关一次就行
        let Some(path) = self.path.clone() else {
            // 别的标签还是脏的就别急着另存为，先把它们写掉
            if self.save_background_tabs() {
                self.pending_close = false;
                self.close_after_save_as = true;
                self.save_as(&SaveAs, window, cx);
                return;
            }
            self.pending_close = false;
            self.close_after_save_as = false;
            cx.notify();
            return;
        };
        if self.save_to(path) {
            if !self.save_background_tabs() {
                self.pending_close = false;
                cx.notify();
                return;
            }
            self.pending_close = false;
            self.force_close = true;
            persist::remember_window(window);
            persist::ui_save();
            window.remove_window();
        } else {
            // 写盘失败就别关，把错误留在状态栏里
            self.pending_close = false;
            cx.notify();
        }
    }

    /// 关窗前把非活动标签里的脏文档也写回。全部成功返回 true；
    /// 有标签没路径（从没存过）就写不了，留在状态栏里让人先切过去另存为。
    fn save_background_tabs(&mut self) -> bool {
        for (i, slot) in self.tabs.iter_mut().enumerate() {
            let Some(d) = slot.as_mut() else { continue };
            if !d.is_dirty() {
                continue;
            }
            let Some(path) = d.path.clone() else {
                self.status = Some(format!(
                    "第 {} 个标签还没保存过（无路径），先切过去另存为",
                    i + 1
                ));
                return false;
            };
            match std::fs::write(&path, d.editor.document_text()) {
                Ok(_) => d.saved_rev = d.editor.revision,
                Err(e) => {
                    self.status = Some(format!("标签 {} 保存失败：{e}", d.name()));
                    return false;
                }
            }
        }
        true
    }

    /// 确认层「不保存」：放弃改动直接关。
    pub(crate) fn close_discard(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        self.pending_close = false;
        self.force_close = true;
        window.remove_window();
    }

    /// 确认层「取消」：回到编辑。
    pub(crate) fn close_cancel(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.pending_close = false;
        cx.notify();
    }

    /// 是否有未保存的改动
    fn is_dirty(&self) -> bool {
        self.editor.revision != self.saved_rev
    }

    /// 有没有任何一个标签页是脏的（关窗确认要按这个判，而不是只看当前标签）
    fn any_dirty(&self) -> bool {
        self.is_dirty() || self.tabs.iter().flatten().any(|d| d.is_dirty())
    }

    /// 脏标签的个数（关窗确认层上要如实报出来）
    fn dirty_tab_count(&self) -> usize {
        usize::from(self.is_dirty()) + self.tabs.iter().flatten().filter(|d| d.is_dirty()).count()
    }

    /// 把活动文档的状态搬进 `incoming` 的格子，同时把 `incoming` 装进活动字段。
    /// 全程 move：`std::mem::replace` 换出去的是旧值，装进来的是新值，没有一次 clone。
    fn swap_active(&mut self, incoming: Doc) -> Doc {
        self.images.clear();
        self.image_pending.clear();
        // 只读是当前这一份的心态，不跟着标签走
        self.editor.read_only = false;
        Doc {
            editor: std::mem::replace(&mut self.editor, incoming.editor),
            path: std::mem::replace(&mut self.path, incoming.path),
            saved_rev: std::mem::replace(&mut self.saved_rev, incoming.saved_rev),
            base_dir: std::mem::replace(&mut self.base_dir, incoming.base_dir),
            disk_text: std::mem::replace(&mut self.disk_text, incoming.disk_text),
        }
    }

    /// 切到第 `target` 个标签
    fn switch_tab(&mut self, target: usize) {
        if target == self.active_tab || target >= self.tabs.len() {
            return;
        }
        let Some(incoming) = self.tabs[target].take() else {
            return;
        };
        let current = self.swap_active(incoming);
        self.tabs[self.active_tab] = Some(current);
        self.active_tab = target;
        // 换了一份文档，查找面板和内存里的命中都得作废
        self.search_open = false;
        self.search_hits.clear();
        self.search_query.clear();
        self.replace_open = false;
        self.replace_with.clear();
        self.replace_focus = 0;
        self.last_caret = None;
        self.history_preview = false;
        self.auto = AutoSave::default();
        self.sync_project();
        self.save_session();
    }

    /// 把「现在开着哪些标签」写进会话文件，下次启动照着恢复。
    ///
    /// 全局 `session.txt` 之外，探测到项目根时再写一份**按项目**的现场：
    /// 双击某本书的一章打开，能把这本书上次开着的标签一起找回来。
    fn save_session(&self) {
        let mut files = Vec::with_capacity(self.tabs.len());
        let mut active = 0usize;
        for (i, slot) in self.tabs.iter().enumerate() {
            let path = if i == self.active_tab {
                self.path.clone()
            } else {
                slot.as_ref().and_then(|d| d.path.clone())
            };
            if let Some(p) = path {
                if i == self.active_tab {
                    active = files.len();
                }
                files.push(p);
            }
        }
        session_save(&files, active);
        if let Some(root) = &self.project_root {
            project_session_save(root, &files, active);
        }
    }

    /// 字号改了之后要把所有标签页的排版都按新字号重排一遍。
    /// 活动文档之外的那些也必须重建：它们的 `LayoutCache` 里还留着旧字号的块高，
    /// 切回去会看到「行距还是旧的、光标却按新字号线走」。
    fn reflow_font(&mut self) {
        let size = fs();
        let ratio = line_ratio();
        let Editor { layout, doc, .. } = &mut self.editor;
        layout.set_font_size(size, &doc.blocks);
        layout.set_line_ratio(ratio, &doc.blocks);
        for d in self.tabs.iter_mut().flatten() {
            let Editor { layout, doc, .. } = &mut d.editor;
            layout.set_font_size(size, &doc.blocks);
            layout.set_line_ratio(ratio, &doc.blocks);
        }
    }

    fn zoom_by(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.zoom_to(fs() + delta, cx);
    }

    fn zoom_to(&mut self, size: f32, cx: &mut Context<Self>) {
        let next = size.clamp(FONT_MIN, FONT_MAX);
        if (next - fs()).abs() < 0.01 {
            return;
        }
        set_fs(next);
        self.reflow_font();
        self.status = Some(format!("字号 {:.0}px", next));
        ui_save();
        cx.notify();
    }

    fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_by(1.0, cx);
    }

    fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_by(-1.0, cx);
    }

    fn zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_to(FONT_SIZE, cx);
    }

    /// Ctrl+Shift+E：导出一份独立 HTML。先弹保存框再问，避免用户挑完路径才被告知没内容；
    /// 生成逻辑在 core（`markdocs_core::export::to_html`），这里只负责路径和状态提示。
    fn export_html(&mut self, _: &ExportHtml, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self
            .base_dir
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        // 建议文件名跟着当前文档走：README.md → README.html
        let stem = self
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "未命名".to_string());
        let suggested = format!("{stem}.html");
        // 导出的是「当前这一刻」的文档，所以先把内容定下来再等用户挑路径
        let html = markdocs_core::export::to_html(&self.editor.doc, &stem);
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(p)) => p,
                Ok(Err(e)) => {
                    this.update_in(cx, |v, _, cx| {
                        v.status = Some(format!("导出失败：{e}"));
                        cx.notify();
                    })
                    .ok();
                    return;
                }
                Err(_) => return,
            };
            let Some(path) = picked else { return };
            this.update_in(cx, |v, _, cx| {
                v.status = Some(match std::fs::write(&path, &html) {
                    Ok(_) => format!("已导出 HTML → {}", path.display()),
                    Err(e) => format!("导出失败：{e}"),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Ctrl+N：新开一个空白标签
    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let blank = build_editor(window, "", None, None);
        let fresh = Doc {
            editor: blank,
            path: None,
            saved_rev: 0,
            base_dir: None,
            disk_text: None,
        };
        let current = self.swap_active(fresh);
        self.tabs[self.active_tab] = Some(current);
        self.tabs.push(None);
        self.active_tab = self.tabs.len() - 1;
        self.search_open = false;
        self.search_hits.clear();
        self.search_query.clear();
        self.replace_open = false;
        self.replace_with.clear();
        self.replace_focus = 0;
        self.status = None;
        self.last_caret = None;
        self.sync_project();
        self.save_session();
        cx.notify();
    }

    /// Ctrl+W：关掉当前标签。脏的先拦，最后一个标签关掉就换个空白文档（窗口不关）。
    fn close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_dirty() {
            self.status = Some("当前标签有未保存改动：先 Ctrl+S 保存再关".to_string());
            cx.notify();
            return;
        }
        if self.tabs.len() == 1 {
            // 只剩一个：换成空白文档，而不是把窗口关掉
            let blank = build_editor(window, "", None, None);
            self.editor = blank;
            self.path = None;
            self.base_dir = None;
            self.disk_text = None;
            self.saved_rev = self.editor.revision;
            self.images.clear();
            self.image_pending.clear();
            self.status = None;
            self.search_open = false;
            self.sync_project();
            self.save_session();
            cx.notify();
            return;
        }
        let idx = self.active_tab;
        // 先把活动那一格（None）删掉，剩下 n-1 格全是 Some
        self.tabs.remove(idx);
        // 优先接管右边那格（删掉后它正好挪到 idx 位置），没有就接管最后一格
        let next = if idx < self.tabs.len() { idx } else { idx - 1 };
        if let Some(incoming) = self.tabs[next].take() {
            // 当前活动文档不要了，swap 回来直接丢掉
            let stale = self.swap_active(incoming);
            drop(stale);
        }
        self.active_tab = next;
        self.search_open = false;
        self.search_hits.clear();
        self.search_query.clear();
        self.replace_open = false;
        self.replace_with.clear();
        self.replace_focus = 0;
        self.status = None;
        self.last_caret = None;
        self.sync_project();
        self.save_session();
        cx.notify();
    }

    /// 点标签上的 ×：关掉「任意」一格，不只是当前活动那格
    fn close_tab_at(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        if idx == self.active_tab {
            self.close_tab(window, cx);
            return;
        }
        // 后台那格：脏的就先不关（和 Ctrl+W 的策略一致），免得悄悄丢改动
        if self.tabs[idx]
            .as_ref()
            .map(|d| d.is_dirty())
            .unwrap_or(false)
        {
            self.status = Some("该标签有未保存修改，先切过去保存或 Ctrl+W".to_string());
            cx.notify();
            return;
        }
        self.tabs.remove(idx);
        // 活动格是唯一那个 None，重排后按位置重新认领它，索引自然跟着走
        self.active_tab = self.tabs.iter().position(|t| t.is_none()).unwrap_or(0);
        self.sync_project();
        self.save_session();
        cx.notify();
    }

    /// 把一个标签从 from 挪到 to（拖拽重排用）
    /// 拖标签落下：有竖线就按竖线的位置插，没有就按落到的那个标签算。
    /// `at` 是「插在第几个标签之前」，换成移除源标签之后的下标再交给 `move_tab`。
    fn drop_tab(&mut self, from: usize, at: Option<usize>, cx: &mut Context<Self>) {
        self.tab_drop_hint = None;
        let n = self.tabs.len();
        if from >= n {
            return;
        }
        let at = at.unwrap_or(from).min(n);
        let to = if at > from { at - 1 } else { at };
        self.move_tab(from, to.min(n.saturating_sub(1)), cx);
        cx.notify();
    }

    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        let v = self.tabs.remove(from);
        self.tabs.insert(to, v);
        // 同上：None 那一格挪到哪，活动索引就跟到哪
        self.active_tab = self.tabs.iter().position(|t| t.is_none()).unwrap_or(0);
        cx.notify();
    }

    /// Ctrl+Tab / Ctrl+Shift+Tab：循环切标签
    fn cycle_tab(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.tabs.len() as isize;
        if n <= 1 {
            return;
        }
        let target = (self.active_tab as isize + delta).rem_euclid(n) as usize;
        self.switch_tab(target);
        cx.notify();
    }

    fn next_tab(&mut self, _: &NextTab, _: &mut Window, cx: &mut Context<Self>) {
        self.cycle_tab(1, cx);
    }

    fn prev_tab(&mut self, _: &PrevTab, _: &mut Window, cx: &mut Context<Self>) {
        self.cycle_tab(-1, cx);
    }

    fn new_tab_action(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.new_tab(window, cx);
    }

    fn close_tab_action(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab(window, cx);
    }

    /// 标签栏一行的数据：名字 + 是否脏（活动那一格要现算）
    fn tab_entries(&self) -> Vec<(String, bool)> {
        (0..self.tabs.len())
            .map(|i| {
                if i == self.active_tab {
                    let name = self
                        .path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "未命名".to_string());
                    (name, self.is_dirty())
                } else {
                    let d = self.tabs[i].as_ref();
                    match d {
                        Some(d) => (d.name(), d.is_dirty()),
                        None => ("未命名".to_string(), false),
                    }
                }
            })
            .collect()
    }

    /// 文档里出现的图片目标（按源码里写的原样，可能是相对路径）
    fn image_urls(&self) -> Vec<String> {
        let md = self.editor.document_text();
        let mut out: Vec<String> = Vec::new();
        let mut rest = md.as_str();
        while let Some(i) = rest.find("![") {
            let after = &rest[i + 2..];
            let Some(j) = after.find("](") else { break };
            let after2 = &after[j + 2..];
            let Some(k) = after2.find(')') else { break };
            let target = after2[..k].trim();
            // `![](a.png "标题")`：取第一个空白前的部分，再去掉 <> 包裹
            let url = target.split_whitespace().next().unwrap_or(target);
            let url = url.trim_start_matches('<').trim_end_matches('>');
            if !url.is_empty() && !out.iter().any(|u| u == url) {
                out.push(url.to_string());
            }
            rest = after2;
        }
        out
    }

    /// 把本地图片传到 PicGo 图床，文档里的链接就地换成远程地址。
    /// 探活失败 / 单张上传失败都保持原样，不留半截状态。
    fn upload_images(&mut self, cx: &mut Context<Self>) {
        let ep = picgo::endpoint();
        let urls = self.image_urls();
        let mut todo: Vec<(String, std::path::PathBuf)> = Vec::new();
        for u in &urls {
            if net::is_remote(u) || u.starts_with("data:") {
                continue;
            }
            if let Some(p) = image::resolve_image_path(u, self.base_dir.as_deref()) {
                if p.is_file() {
                    todo.push((u.clone(), p));
                }
            }
        }
        if todo.is_empty() {
            self.status = Some(i18n::t("image.upload_none").to_string());
            cx.notify();
            return;
        }
        if let Err(e) = picgo::probe(&ep) {
            self.status = Some(i18n::fill(i18n::t("picgo.hint"), "e", &e));
            cx.notify();
            return;
        }
        let mut ok = 0usize;
        for (written, path) in todo {
            match picgo::upload(&ep, &path) {
                Ok(url) => {
                    // 源码里的写法可能有多处（正文引用、封面、缩略图），一次全换
                    let n = self.editor.replace_image_url(&written, &url);
                    if std::env::var("MARKDOCS_NETLOG").is_ok() {
                        let line = format!("{written} -> {url} (替换 {n} 处)\n");
                        let _ = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(std::env::temp_dir().join("markdocs-net.log"))
                            .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
                    }
                    // 顺手把解码缓存里的旧 key 也指向新地址，界面不用等下次解码
                    if let Some(cached) = self.images.remove(&written) {
                        self.images.insert(url, cached);
                    }
                    ok += 1;
                }
                Err(e) => {
                    self.status = Some(format!("第 {} 张没传上去：{e}", ok + 1));
                    cx.notify();
                    return;
                }
            }
        }
        self.status = Some(i18n::fill(i18n::t("image.uploaded"), "n", &ok.to_string()));
        cx.notify();
    }

    /// 手动通道：起后台线程查更新（自动通道走 `update::begin_check_delayed`，共用同一套状态）
    fn check_update(&mut self, cx: &mut Context<Self>) {
        update::begin_check();
        self.status = Some(i18n::t("update.checking").to_string());
        cx.notify();
    }

    /// 跳过这一版：记下版本号落盘，之后自动检查、手动检查都不再拿它来烦。
    fn skip_version(&mut self, cx: &mut Context<Self>) {
        let update::Phase::Ready { ver, .. } = update::phase() else {
            self.status = Some(i18n::t("update.not_ready").to_string());
            cx.notify();
            return;
        };
        update::set_skip_version(Some(&ver));
        update::reset_phase();
        ui_save();
        self.status = Some(i18n::fill(i18n::t("update.skipped"), "v", &ver));
        cx.notify();
    }

    /// 取消跳过：清掉记下的版本号，下一次检查照常提示
    fn unskip_version(&mut self, cx: &mut Context<Self>) {
        update::set_skip_version(None);
        ui_save();
        self.status = Some(i18n::t("update.unskipped").to_string());
        cx.notify();
    }

    /// 切「启动时自动检查更新」：只改 `ui.txt` 的 `update=`，下次启动生效
    fn toggle_auto_update(&mut self, cx: &mut Context<Self>) {
        let on = !update::auto_check_enabled();
        update::set_auto_check(on);
        // 开关落盘：`ui_save` 会写 `update=` 那一行
        ui_save();
        self.status = Some(format!(
            "{}：{}",
            i18n::t("cfg.auto_update"),
            if on {
                i18n::t("set.on")
            } else {
                i18n::t("set.off")
            }
        ));
        cx.notify();
    }

    /// 装更新：先把内存里「开着哪些标签」落盘（新版本起来照着恢复），有脏标签直接拒绝。
    ///
    /// 装完直接退进程，不靠「关掉某个窗口」顺带退出：设置现在是独立窗口，
    /// 关主窗也未必能退出（设置窗还开着），而 helper 只等进程结束。
    fn install_update(&mut self, cx: &mut Context<Self>) {
        match update::phase() {
            update::Phase::Ready { ver, zip } => {
                if self.any_dirty() {
                    self.status = Some(i18n::fill(
                        i18n::t("update.dirty"),
                        "n",
                        &self.dirty_tab_count().to_string(),
                    ));
                    cx.notify();
                    return;
                }
                match update::install(&zip) {
                    Ok(()) => {
                        self.save_session();
                        self.status = Some(i18n::fill(i18n::t("update.installing"), "v", &ver));
                        cx.notify();
                        // helper 在等本进程退出：直接退出，别让用户以为卡住了
                        cx.quit();
                    }
                    Err(e) => {
                        self.status = Some(i18n::fill(i18n::t("update.failed"), "e", &e));
                        cx.notify();
                    }
                }
            }
            update::Phase::Downloading { ver } => {
                self.status = Some(i18n::fill(i18n::t("update.downloading"), "v", &ver));
                cx.notify();
            }
            // 查过了、线上没有更新的：报「已是最新」，别让用户以为没查过
            update::Phase::UpToDate { ver } => {
                self.status = Some(i18n::fill(i18n::t("update.latest"), "v", &ver));
                cx.notify();
            }
            _ => {
                self.status = Some(i18n::t("update.not_ready").to_string());
                cx.notify();
            }
        }
    }

    /// 图片走「读到就缓存」的策略：本地图同步解码足够，
    /// 远程图（http/https）一律丢到后台线程抓，冷却期内只画占位框。
    fn image_for(&mut self, url: &str) -> Option<Arc<RenderImage>> {
        if let Some(hit) = self.images.get(url) {
            return hit.clone();
        }
        let remote = net::is_remote(url);
        if remote {
            // 冷却期内不再发请求：占位框 + 「点击重试」
            if image::remote_cooling(url) {
                return None;
            }
            // 后台抓：起线程后这一帧先空着，结果由 200ms 轮询搬进缓存
            if image::start_remote(url) {
                self.image_pending.push(url.to_string());
            }
            return None;
        }
        // 已经排进队列：这一帧先留空，等下一帧的额度
        if self.image_pending.iter().any(|u| u == url) {
            return None;
        }
        if self.image_budget == 0 {
            self.image_pending.push(url.to_string());
            return None;
        }
        self.image_budget -= 1;
        let loaded = load_image(url, self.base_dir.as_deref());
        self.images.insert(url.to_string(), loaded.clone());
        loaded
    }

    fn window_title(&self) -> String {
        let name = match &self.path {
            Some(p) => p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
            None => "未命名".to_string(),
        };
        if self.is_dirty() {
            format!("● MarkDocs — {name}")
        } else {
            format!("MarkDocs — {name}")
        }
    }

    /// 右键：先按点击位置落光标（和左键同一套命中测试），再按块的类型摆菜单。
    fn on_right_click(&mut self, e: &MouseDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.ctx_menu = None;
        let Some(bounds) = self.last_bounds else {
            return;
        };
        if e.position.x < bounds.left()
            || e.position.x > bounds.right()
            || e.position.y < bounds.top()
            || e.position.y > bounds.bottom()
        {
            cx.notify();
            return;
        }
        if let Some((block, byte)) = self.hit_test(e.position.x, e.position.y) {
            self.editor.set_caret(block, byte);
        }
        let kind = self.editor.doc.blocks[self.editor.caret.block].kind;
        let (x, y) = (f32::from(e.position.x), f32::from(e.position.y));
        // 靠右边 / 下边就翻到另一侧，别让菜单出窗
        let (w, h) = (menu::PANEL_W, 30.0 * 16.0 + 24.0);
        let x = if x + w > f32::from(bounds.right()) {
            (x - w).max(0.0)
        } else {
            x
        };
        let y = if y + h > f32::from(bounds.bottom()) {
            (y - h).max(0.0)
        } else {
            y
        };
        self.ctx_menu = Some(CtxMenu::new(x, y, kind));
        cx.notify();
    }

    fn run_ctx(&mut self, action: CtxAction, window: &mut Window, cx: &mut Context<Self>) {
        self.ctx_menu = None;
        match action {
            CtxAction::Cut => self.cut(&Cut, window, cx),
            CtxAction::Copy => self.copy(&Copy, window, cx),
            CtxAction::Paste => self.paste(&Paste, window, cx),
            CtxAction::CopyAsMarkdown => self.copy_markdown(&CopyMarkdown, window, cx),
            CtxAction::CopyAsHtml => self.copy_html(&CopyHtml, window, cx),
            CtxAction::PastePlain => self.paste_plain(&PastePlain, window, cx),
            CtxAction::Bold => self.toggle_bold(&ToggleBold, window, cx),
            CtxAction::Italic => self.toggle_italic(&ToggleItalic, window, cx),
            CtxAction::InlineCode => self.toggle_inline_code(&ToggleInlineCode, window, cx),
            CtxAction::Link => self.insert_link(&InsertLink, window, cx),
            CtxAction::Quote => self.block_quote(&BlockQuote, window, cx),
            CtxAction::Bullet => self.block_bullet(&BlockBullet, window, cx),
            CtxAction::Ordered => self.block_ordered(&BlockOrdered, window, cx),
            CtxAction::Task => self.block_task(&BlockTask, window, cx),
            CtxAction::Paragraph => self.heading_level(None, cx),
            CtxAction::Heading(level) => self.heading_level(Some(level), cx),
            CtxAction::InsertTable => self.insert_table(&InsertTable, window, cx),
            CtxAction::InsertCodeBlock => self.insert_code_block(&InsertCodeBlock, window, cx),
            CtxAction::InsertDivider => self.insert_divider(&InsertDivider, window, cx),
            CtxAction::InsertImage => self.upload_images(cx),
            CtxAction::TableRowAbove => self.table_op(TableOp::RowAbove, cx),
            CtxAction::TableRowBelow => self.table_op(TableOp::RowBelow, cx),
            CtxAction::TableRowDelete => self.table_op(TableOp::DeleteRow, cx),
            CtxAction::TableColLeft => self.table_op(TableOp::ColLeft, cx),
            CtxAction::TableColRight => self.table_op(TableOp::ColRight, cx),
            CtxAction::TableColDelete => self.table_op(TableOp::DeleteCol, cx),
            CtxAction::MoveBlockUp => self.move_block_up(&MoveBlockUp, window, cx),
            CtxAction::MoveBlockDown => self.move_block_down(&MoveBlockDown, window, cx),
            CtxAction::MoveSectionUp => self.move_section_up(&MoveSectionUp, window, cx),
            CtxAction::MoveSectionDown => self.move_section_down(&MoveSectionDown, window, cx),
        }
        cx.notify();
    }

    fn on_mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // 右键菜单开着时左键点正文：只收起它
        if self.ctx_menu.take().is_some() {
            cx.notify();
            return;
        }
        // 确认层在前时，正文不接受点击（否则点确认按钮会顺带把光标挪走）
        if self.pending_close {
            return;
        }
        // 浮层（导出面板 / 快速打开 / 最近 / 语言菜单）盖着时正文不接点击
        if self.export_panel_open
            || self.palette.open
            || self.show_recent
            || self.lang_menu.is_some()
        {
            return;
        }
        // 菜单 / 主题下拉展开时点正文任意处：只收起它们，不挪光标
        if self.menu_open || self.theme_menu {
            self.menu_open = false;
            self.theme_menu = false;
            self.open_submenu = None;
            self.open_group = None;
            cx.notify();
            return;
        }
        // 点在正文区域外（顶部菜单栏、标签栏、左侧项目导航、状态栏）：不碰光标
        if let Some(bounds) = self.last_bounds {
            if e.position.x < bounds.left()
                || e.position.x > bounds.right()
                || e.position.y < bounds.top()
                || e.position.y > bounds.bottom()
            {
                return;
            }
        }
        // Ctrl+点击链接：交系统浏览器打开（和 Typora 一致，普通点击还是放光标）
        if e.modifiers.control && !e.modifiers.alt {
            // 脚注引用优先：点了上标就跳到文末定义处（和 Typora 一样就地跳转，不开浏览器）
            if let Some(label) = self.footnote_at(point(e.position.x, e.position.y)) {
                self.jump_to_footnote(&label);
                cx.notify();
                return;
            }
            if let Some(link) = self.link_at(point(e.position.x, e.position.y)) {
                if matches!(link.kind, markdocs_core::model::LinkKind::Wiki) {
                    self.open_wiki(link.href.clone(), window, cx);
                } else {
                    self.open_link(&link.href);
                }
                cx.notify();
                return;
            }
            // 不在链接上：Ctrl+点击加一枚副光标（多选区）
            if let Some((block, byte)) = self.hit_test(e.position.x, e.position.y) {
                self.editor.add_caret(block, byte);
                cx.notify();
                return;
            }
        }
        // 任务列表勾选框：点方框只切状态，不挪光标
        if let Some(idx) = task_box_at(&self.task_boxes, e.position) {
            self.editor.toggle_task(idx);
            cx.notify();
            return;
        }
        // 远程图占位框：点一下清掉失败记录，下一帧重新抓
        if let Some(url) = draw::image_box_at(&self.image_fail_boxes, e.position) {
            image::clear_remote_fail(&url);
            self.images.remove(&url);
            self.status = Some(i18n::t("image.retrying").to_string());
            cx.notify();
            return;
        }
        // 代码块头部：左侧语言标签先查（点它开菜单），其余位置折叠/展开
        if let Some(idx) = task_box_at(&self.lang_boxes, e.position) {
            self.lang_menu = Some(idx);
            cx.notify();
            return;
        }
        if let Some(idx) = task_box_at(&self.fold_boxes, e.position) {
            self.toggle_fold_at(idx, cx);
            return;
        }
        // 表格列边界：按住拖列宽，双击回自适应（不挪光标、不清选区）
        if let Some((idx, col)) = draw::grip_at(&self.col_grips, e.position) {
            let now = std::time::Instant::now();
            let dbl = matches!(self.col_dbl, Some((t, b, c))
                if b == idx && c == col && now.duration_since(t) < std::time::Duration::from_millis(450));
            self.col_dbl = if dbl { None } else { Some((now, idx, col)) };
            if dbl {
                let blocks = &self.editor.doc.blocks;
                if self.editor.layout.clear_col_widths(idx, blocks) {
                    self.status = Some("表格列宽已回到自适应".to_string());
                    cx.notify();
                }
                return;
            }
            let base = self
                .editor
                .layout
                .cache_peek(idx)
                .and_then(|l| l.table.as_ref())
                .map(|t| t.col_w.clone());
            if let Some(base) = base {
                self.col_drag = Some(ColDrag {
                    block: idx,
                    col,
                    base,
                    x: e.position.x.as_f32(),
                });
                return;
            }
        }
        self.selecting = true;
        if let Some((block, byte)) = self.hit_test(e.position.x, e.position.y) {
            self.editor.set_caret(block, byte);
            // 双击选词、三击选整行（和 Typora 一致）
            match e.click_count {
                2 => self.editor.select_word(),
                3 => self.editor.select_line(),
                _ => {}
            }
            cx.notify();
        }
        self.sel_anchor = Some(self.editor.caret);
    }

    /// 折叠集落盘（只在代码块折叠态变化时调）。
    fn save_folds(&self) {
        if let Some(p) = &self.path {
            folds::save(p, &folds::collect(&self.editor));
        }
    }

    /// 折叠/展开一个块。代码块折自己，标题折整节。光标在块里时不让折
    /// （字会打进看不见的地方），和 `Editor::set_caret` 的自动展开是同一个理由。
    fn toggle_fold_at(&mut self, idx: usize, cx: &mut Context<Self>) {
        let is_heading = matches!(
            self.editor.doc.blocks.get(idx).map(|b| &b.kind),
            Some(markdocs_core::model::BlockKind::Heading(_))
        );
        let folded_now = if is_heading {
            self.editor.is_section_folded(idx)
        } else {
            self.editor.is_folded(idx)
        };
        if !is_heading && self.editor.caret.block == idx && !folded_now {
            self.status = Some("光标在这个块里，先移开再折叠".to_string());
            cx.notify();
            return;
        }
        if is_heading {
            let on = self.editor.toggle_section_fold(idx).unwrap_or(false);
            self.status = Some(if on {
                "已折叠本节".to_string()
            } else {
                "已展开本节".to_string()
            });
            cx.notify();
            return;
        }
        match self.editor.toggle_fold(idx) {
            Some(on) => {
                self.save_folds();
                let n = self.editor.doc.blocks[idx].text.lines().count();
                self.status = Some(if on {
                    format!("已折叠代码块（{n} 行）")
                } else {
                    "已展开代码块".to_string()
                });
            }
            None => self.status = Some("只有代码块能折叠".to_string()),
        }
        cx.notify();
    }

    /// 给某块换语言：`None` = 去掉语言
    fn set_lang(&mut self, idx: usize, name: Option<&str>, cx: &mut Context<Self>) {
        self.editor.set_fence_lang(idx, name);
        self.lang_menu = None;
        self.status = Some(match name {
            Some(n) => format!("代码块语言：{n}"),
            None => "代码块语言：纯文本".to_string(),
        });
        cx.notify();
    }

    /// 命中的链接（点在链接文字上才算）
    fn link_at(&self, p: Point<Pixels>) -> Option<markdocs_core::model::InlineLink> {
        let (block, byte) = self.hit_test(p.x, p.y)?;
        let b = self.editor.doc.blocks.get(block)?;
        b.links
            .iter()
            .find(|l| byte >= l.start && byte < l.end)
            .cloned()
    }

    /// Ctrl+点击 `[[名字]]`：按项目索引找同名文件并切过去；项目里没有就就地新建一篇，
    /// 重名 / 还没索引仍然只在状态栏说清楚。
    fn open_wiki(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        match self.palette.wiki_target(&name) {
            Ok(path) => {
                self.open_path(&path, window, cx);
                self.status = Some(format!("双链 → {}", path.display()));
            }
            Err(msg) => {
                if self.palette.wiki_state(&name) == crate::palette::WikiState::Missing
                    && self.create_wiki(&name, window, cx)
                {
                    return;
                }
                self.status = Some(format!("[[{name}]] {msg}"));
                cx.notify();
            }
        }
    }

    /// 断链就地新建：落在当前文档同目录（没有文档就项目根），`[[a/b]]` 按相对路径建子目录。
    /// 目标已存在或路径不可用就返回 false，让调用方报原来的原因。
    fn create_wiki(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let rel = name.trim().trim_end_matches(".md").trim();
        let base = self
            .path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .or_else(|| self.project_root.clone());
        let Some(base) = base else {
            return false;
        };
        let Some(target) = Self::wiki_new_path(&base, rel) else {
            return false;
        };
        if target.exists() {
            return false;
        }
        if let Some(dir) = target.parent() {
            if std::fs::create_dir_all(dir).is_err() {
                return false;
            }
        }
        let title = rel.rsplit(['/', '\\']).next().unwrap_or(rel);
        if std::fs::write(&target, format!("# {title}\n")).is_err() {
            return false;
        }
        // 新文件必须先进索引：不然这一篇里的双链会全被判成断链
        let root = self.project_root.clone().unwrap_or(base);
        self.palette.rebuild(&root);
        self.open_path(&target, window, cx);
        self.status = Some(format!("已新建笔记 {}", target.display()));
        true
    }

    /// 断链新建的目标路径：`base` 下按 `rel` 定位（`a/b` 建子目录），空名与 `..` 一律不走
    fn wiki_new_path(base: &std::path::Path, rel: &str) -> Option<std::path::PathBuf> {
        let rel = rel.trim().trim_end_matches(".md").trim();
        if rel.is_empty() {
            return None;
        }
        let mut target = base.to_path_buf();
        for seg in rel
            .split(['/', '\\'])
            .filter(|s| !s.is_empty() && *s != "..")
        {
            target.push(seg);
        }
        target.set_extension("md");
        Some(target)
    }

    /// 命中的脚注引用（点上标数字才算）
    fn footnote_at(&self, p: Point<Pixels>) -> Option<String> {
        let (block, byte) = self.hit_test(p.x, p.y)?;
        let b = self.editor.doc.blocks.get(block)?;
        b.footnotes
            .iter()
            .find(|(s, e, _)| byte >= *s && byte < *e)
            .map(|(_, _, label)| label.clone())
    }

    /// 跳到该标签的脚注定义行（定义行本身不可见，落在它前一块的末尾附近更符合直觉：
    /// 直接滚到定义行的排版位置，光标停在定义块上）。
    fn jump_to_footnote(&mut self, label: &str) {
        let target = self.editor.doc.blocks.iter().position(|b| {
            b.kind == BlockKind::FootnoteDef
                && b.footnotes
                    .first()
                    .map(|(_, _, l)| l.as_str() == label)
                    .unwrap_or(false)
        });
        match target {
            Some(idx) => {
                self.editor.set_caret(idx, 0);
                self.editor.ensure_laid_out(idx);
                let top = self.editor.layout.y_of(idx);
                self.editor.scroll = top;
                self.status = Some(format!("脚注 [^{label}]"));
            }
            None => self.status = Some(format!("找不到脚注 [^{label}] 的定义")),
        }
    }

    /// 用系统默认程序打开链接。只放行网络协议，避免文档里的 `file:`、`javascript:` 乱来。
    fn open_link(&mut self, href: &str) {
        let ok = href.starts_with("http://")
            || href.starts_with("https://")
            || href.starts_with("mailto:");
        if !ok {
            self.status = Some(format!("不支持的链接协议：{href}"));
            return;
        }
        let spawned = {
            #[cfg(target_os = "windows")]
            {
                std::process::Command::new("cmd")
                    .args(["/C", "start", "", href])
                    .spawn()
            }
            #[cfg(not(target_os = "windows"))]
            {
                std::process::Command::new("xdg-open").arg(href).spawn()
            }
        };
        self.status = Some(match spawned {
            Ok(_) => format!("已打开 {href}"),
            Err(e) => format!("打开失败：{e}"),
        });
    }

    fn on_mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        // 拖表格列边界：相邻两列原地换宽，别的列与总宽都不动
        if let Some(d) = self.col_drag.as_ref() {
            let delta = e.position.x.as_f32() - d.x;
            let (block, col) = (d.block, d.col);
            let mut w = d.base.clone();
            if col + 1 < w.len() {
                let pair = d.base[col] + d.base[col + 1];
                let left = (d.base[col] + delta).clamp(COL_MIN, pair - COL_MIN);
                w[col] = left;
                w[col + 1] = pair - left;
                let blocks = &self.editor.doc.blocks;
                if self.editor.layout.set_col_widths(block, w, blocks) {
                    cx.notify();
                }
            }
            return;
        }
        // 拖分隔条：面板从窗口左边起算，鼠标 x 就是新宽度
        if self.nav_resizing {
            persist::set_nav_w(e.position.x.as_f32());
            cx.notify();
            return;
        }
        if !self.selecting {
            // 掠过列边界时把这条线点亮，让人知道这里能拖
            let h = draw::grip_at(&self.col_grips, e.position);
            if h != self.col_hover {
                self.col_hover = h;
                cx.notify();
            }
            return;
        }
        if let Some((block, byte)) = self.hit_test(e.position.x, e.position.y) {
            if self.editor.caret.block != block {
                self.editor.set_caret(block, byte);
                self.editor.anchor = self.sel_anchor;
                cx.notify();
            } else if self.editor.caret.byte != byte {
                self.editor.caret.byte = byte;
                self.editor.anchor = self.sel_anchor;
                cx.notify();
            }
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
        self.sel_anchor = None;
        self.col_drag = None;
        // 拖完才落盘：拖动过程中每帧写文件没必要
        if self.nav_resizing {
            self.nav_resizing = false;
            persist::ui_save();
        }
    }

    /// 点击命中：用缓存的块高度定位块，再在块内按字符宽度定位字节。
    fn hit_test(&self, x: Pixels, y: Pixels) -> Option<(usize, usize)> {
        let bounds = self.last_bounds?;
        let scroll = self.editor.scroll;
        let doc_y = y - bounds.top() + px(scroll as f32);
        let idx = self.editor.layout.block_at(doc_y.as_f32() as f64);
        let block = self.editor.doc.blocks.get(idx)?;
        let block_top = self.editor.layout.y_of(idx) as f32;
        let layout = self
            .editor
            .layout
            .cache_peek(idx)
            .cloned()
            .unwrap_or_else(|| {
                Arc::new(markdocs_core::layout::layout_block_cols(
                    block,
                    self.editor.layout.metrics(),
                    &[],
                    true,
                    self.editor.layout.col_widths(block),
                ))
            });
        let rel_y = doc_y.as_f32() - block_top;
        // 表格是二维的：先按 y 定行，再按 x 定列，最后单元格内按字宽定字节
        if let Some(t) = &layout.table {
            let row = t.row_of_y(rel_y);
            let y_in_row = rel_y - t.row_top(row);
            let inner = (x - bounds.left() - plan_content_left(bounds)).as_f32();
            return Some((
                idx,
                t.byte_at(
                    &block.text,
                    row,
                    y_in_row,
                    inner,
                    self.editor.layout.metrics(),
                ),
            ));
        }
        // 行高不再统一（图片行按图片高），所以按累计高度找行，而不是除法
        let mut dy = 0.0f32;
        let mut line_i = 0usize;
        for (k, l) in layout.lines.iter().enumerate() {
            line_i = k;
            if rel_y < dy + l.h {
                break;
            }
            dy += l.h;
        }
        let line = match layout.lines.get(line_i) {
            Some(l) => l,
            // 图片块没有文本行：点它就算点在块首
            None => match layout.lines.last() {
                Some(l) => l,
                None => return Some((idx, 0)),
            },
        };
        // 点在独占一行的图片上：光标落到这个对象字符之前
        if line.is_object() {
            return Some((idx, line.start));
        }
        // 逐片段找最近的字节边界：文本段按累计字宽，图片按左右沿
        let target = (x - bounds.left() - plan_content_left(bounds)).as_f32();
        let mut best = line.start;
        let mut best_d = f32::MAX;
        for p in &line.pieces {
            match *p {
                Piece::Text { start, end, x: px0 } => {
                    let end = end.min(block.text.len());
                    let mut acc = px0;
                    for (b, c) in block.text[start.min(end)..end].char_indices() {
                        let w = self.editor.layout.metrics().char_width(
                            c,
                            block.style_at(start + b),
                            1.0,
                        );
                        let d = (acc - target).abs();
                        if d < best_d {
                            best_d = d;
                            best = start + b;
                        }
                        acc += w;
                    }
                    let d = (acc - target).abs();
                    if d < best_d {
                        best_d = d;
                        best = end;
                    }
                }
                Piece::Image { pos, x: px0, w, .. } => {
                    let (l, r) = (px0, px0 + w);
                    let d = (l - target).abs().min((r - target).abs());
                    if d < best_d {
                        best_d = d;
                        best = if target > l + (r - l) * 0.5 {
                            pos + 3
                        } else {
                            pos
                        };
                    }
                }
            }
        }
        Some((idx, best))
    }
}

impl EntityInputHandler for MarkDocs {
    /// Ctrl / Alt 按住时不要抢键盘事件。
    ///
    /// gpui 在 Windows 上把「按住 Ctrl 的字母键」判成 `prefer_character_input`，
    /// 只要输入处理器说自己收文本，就会优先走字符输入、跳过 key binding——
    /// 于是 Ctrl+F、Ctrl+S、Ctrl+/ 这些绑定一个都不触发（既没动作，也没字）。
    /// 这里在按下 Ctrl/Alt/Win 时把它交还给快捷键派发。
    fn accepts_text_input(&self, window: &mut Window, _cx: &mut Context<Self>) -> bool {
        let m = window.modifiers();
        !(m.control || m.alt || m.platform)
    }

    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let block = &self.editor.doc.blocks[self.editor.caret.block];
        let start = offsets::utf16_to_byte(&block.text, range_utf16.start);
        let end = offsets::utf16_to_byte(&block.text, range_utf16.end);
        actual_range.replace(
            offsets::byte_to_utf16(&block.text, start)..offsets::byte_to_utf16(&block.text, end),
        );
        Some(block.text[start..end].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (a, b) = self
            .editor
            .selection_range()
            .unwrap_or((self.editor.caret, self.editor.caret));
        if a.block != b.block {
            return None;
        }
        let text = &self.editor.doc.blocks[a.block].text;
        Some(UTF16Selection {
            range: offsets::byte_to_utf16(text, a.byte)..offsets::byte_to_utf16(text, b.byte),
            reversed: false,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let idx = self.editor.caret.block;
        let text = self.editor.doc.blocks[idx].text.clone();
        self.editor.caret.byte = offsets::utf16_to_byte(&text, range_utf16.end);
        self.editor.anchor = Some(markdocs_core::Caret {
            block: idx,
            byte: offsets::utf16_to_byte(&text, range_utf16.start),
        });
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let text = &self.editor.doc.blocks[self.editor.caret.block].text;
        Some(text.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.editor.composition.as_ref().map(|c| {
            let text = &self.editor.doc.blocks[self.editor.caret.block].text;
            let start = self.editor.caret.byte;
            offsets::byte_to_utf16(text, start)
                ..offsets::byte_to_utf16(text, start) + c.encode_utf16().count()
        })
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.editor.composition = None;
        cx.notify();
    }

    /// 上屏 / 粘贴 / 输入法提交都走这里。
    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.composition = None;
        // 大纲过滤输入态：字符写进过滤词，不碰文档
        if self.outline_filter_on {
            let t: String = new_text
                .chars()
                .filter(|c| *c != '\n' && *c != '\r')
                .collect();
            if !t.is_empty() {
                self.outline_filter.push_str(&t);
                self.outline_scroll_rows = 0.0;
                cx.notify();
            }
            return;
        }
        // 斜杠命令：空段落起手敲 `/` 就开命令面板（`/` 不落进文档）
        if new_text == "/" && range_utf16.is_none() && self.slash_ready() {
            self.cmd.toggle();
            cx.notify();
            return;
        }
        // 命令面板开着：所有文本输入进过滤串
        if self.cmd.open {
            let t: String = new_text
                .chars()
                .filter(|c| *c != '\n' && *c != '\r')
                .collect();
            if !t.is_empty() {
                self.cmd.push(&t);
            }
            cx.notify();
            return;
        }
        // 快速打开面板开着：所有文本输入进过滤串
        if self.palette.open {
            let t: String = new_text
                .chars()
                .filter(|c| *c != '\n' && *c != '\r')
                .collect();
            if !t.is_empty() {
                self.palette.push(&t);
            }
            cx.notify();
            return;
        }
        // 查找面板开着：所有文本输入都进查询串，不碰文档
        if self.search_open {
            if !new_text.contains('\n') {
                if self.replace_open && self.replace_focus == 1 {
                    self.replace_with.push_str(new_text);
                } else {
                    self.search_query.push_str(new_text);
                    self.refind();
                }
            }
            cx.notify();
            return;
        }
        if let Some(range) = range_utf16.clone() {
            let idx = self.editor.caret.block;
            let text = self.editor.doc.blocks[idx].text.clone();
            self.editor.anchor = Some(markdocs_core::Caret {
                block: idx,
                byte: offsets::utf16_to_byte(&text, range.start),
            });
            self.editor.caret = markdocs_core::Caret {
                block: idx,
                byte: offsets::utf16_to_byte(&text, range.end),
            };
        }
        if new_text.contains('\n') {
            for (i, part) in new_text.split('\n').enumerate() {
                if i > 0 {
                    self.editor.enter();
                }
                if !part.is_empty() {
                    self.editor.insert_text(part);
                }
            }
        } else if range_utf16.is_none() {
            // 单个字直接敲进来时先过一遍自动配对（括号/引号补右符、跳过闭合）
            if !self.editor.typed(new_text) {
                self.editor.insert_text(new_text);
            }
        } else {
            self.editor.insert_text(new_text);
        }
        self.editor.reveal_caret();
        cx.notify();
    }

    /// 输入法组合中（拼音候选阶段）。
    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.compose(new_text);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // 候选窗贴着光标左沿（宽度只给 2px），别让它按整行盒子居中跑到一边去
        self.last_caret
            .map(|b| Bounds::new(b.origin, size(px(2.0), b.size.height)))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (block, byte) = self.hit_test(point.x, point.y)?;
        let text = &self.editor.doc.blocks[block].text;
        Some(offsets::byte_to_utf16(text, byte))
    }
}

// ---------- 启动 ----------

fn load_source(
    path: &std::path::Path,
) -> Result<(String, std::path::PathBuf, String, Vec<(String, Vec<u8>)>), String> {
    use markdocs_core::import::SourceKind;
    if SourceKind::of_path(path) == SourceKind::Markdown {
        let src = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
        return Ok((src, path.to_path_buf(), String::new(), Vec::new()));
    }
    let imp = markdocs_core::import::from_path(path).map_err(|e| format!("导入失败：{e}"))?;
    Ok((
        imp.markdown,
        markdocs_core::import::target_path(path),
        imp.note,
        imp.assets,
    ))
}

/// 把导入带出来的图片写到 `<名字>.assets/`（正文里的相对路径已经指向那里）。
fn write_assets(target: &std::path::Path, assets: &[(String, Vec<u8>)]) -> String {
    if assets.is_empty() {
        return String::new();
    }
    let dir = target.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    for (rel, data) in assets {
        let full = dir.join(rel);
        if let Some(parent) = full.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::write(&full, data).is_err() {
            return "（有图片没写出来）".to_string();
        }
    }
    String::new()
}

/// 标题编号栏宽度：最长编号 + 光标进标题时显形的 `### ` + 两侧留缝。
fn gutter_for_blocks(blocks: &[markdocs_core::model::Block]) -> f32 {
    if !persist::heading_numbers() {
        return 0.0;
    }
    let cw = fs() * 0.56;
    markdocs_core::numbering::gutter_width(&markdocs_core::numbering::headings(blocks), cw)
        + cw * 2.0
        + 8.0
}

fn heading_gutter_of(editor: &Editor) -> f32 {
    gutter_for_blocks(&editor.doc.blocks)
}

/// 从 markdown 源文建一个 Editor：量字宽 → 解析块 → 填图片尺寸。
fn build_editor(
    window: &mut Window,
    source: &str,
    base_dir: Option<&std::path::Path>,
    // 已落盘的文件路径：有它就查解析缓存，重开同一份文件跳过逐行扫描
    cache_key: Option<&std::path::Path>,
) -> Editor {
    let widths = measure_chars(window, source);
    // 图片尺寸按窗口缩放因子折算成逻辑像素，200% 屏上才是 1:1 设备像素
    let scale = window.scale_factor();
    let metrics = Metrics {
        font_size: fs(),
        line_ratio: line_ratio(),
        max_width: CONTENT_WIDTH,
        block_gap: 14.0,
        continuation_indent: CONT_INDENT,
        measure: None,
        // 中西文自动间距默认开；`MARKDOCS_PANGU=0` 可关（对拍照时更容易看差别）
        pangu: std::env::var("MARKDOCS_PANGU")
            .map(|v| v != "0")
            .unwrap_or(true),
        // 全角收尾标点压半宽，同样可关：`MARKDOCS_PUNCT=0`
        punct: std::env::var("MARKDOCS_PUNCT")
            .map(|v| v != "0")
            .unwrap_or(true),
        bare_code: false,
        heading_gutter: 0.0,
    }
    .with_measure(move |c| {
        // 字宽只在 FONT_SIZE 下量过一次，之后按当前字号线性缩放：
        // 字体推进宽度和 ppem 基本成正比，省掉每次改字号重新 shape 全字符集。
        let base = widths.get(&c).copied().unwrap_or(FONT_SIZE * 0.5);
        base * (fs() / FONT_SIZE)
    });

    // 解析缓存：重开同一份文件（多标签来回切、最近列表里点回上一次的稿子）
    // 直接复用上次的块树。键是「路径 + 大小 + mtime」，所以保存后一定重解析。
    let cached = cache_key
        .and_then(markdocs_core::cache::FileKey::of)
        .and_then(|k| markdocs_core::cache::global().lock().unwrap().get(&k));
    let doc = match cached {
        Some(blocks) => Document::from_blocks(blocks),
        None => {
            let doc = build_doc_from_source(source, base_dir, scale);
            if let Some(k) = cache_key.and_then(markdocs_core::cache::FileKey::of) {
                let blocks = doc.blocks.clone();
                markdocs_core::cache::global()
                    .lock()
                    .unwrap()
                    .put(k, blocks);
            }
            doc
        }
    };
    let mut editor = Editor::new(doc, metrics);
    // 编号栏宽度依赖全篇最长编号，得在解析之后才算得出来；重排一次比事后闪烁好
    {
        let gutter = heading_gutter_of(&editor);
        if gutter > 0.0 {
            let mut m = editor.metrics().clone();
            m.heading_gutter = gutter;
            editor.set_metrics(m);
        }
    }
    // 折叠集按文档记盘：重开同一份文件时把代码块折叠回原样
    if let Some(p) = cache_key {
        folds::restore(&mut editor, p);
    }
    editor
}

/// 把 Markdown 源文切成块树。
///
/// 视图层不走 `Editor::from_markdown`，因为还要多做三件事：图片要按真实文件头
/// 和当前 DPI 折算尺寸、围栏语言名要留给标签栏、嵌套层数要就位。
fn build_doc_from_source(source: &str, base_dir: Option<&std::path::Path>, scale: f32) -> Document {
    let mut doc = Document::default();
    for (kind, inl, raw) in inline::parse_document(source) {
        let id = doc.alloc_id();
        let mut b = Block::new(id, kind, inl.text);
        b.runs = inl.runs;
        b.links = inl.links;
        b.footnotes = inl.footnotes;
        b.inline_math = inl.maths;
        // 表格网格：漏了这一句，块高留出来了但画不出内容
        b.table = inl.table;
        // 围栏语言名（` ```rust ` → `rust`）。视图层自己建块，漏了这句界面上
        // 标签永远显示「纯文本」，和 core 里 `from_markdown` 的行为对不上
        b.fence_info = if matches!(kind, BlockKind::CodeFence(_)) {
            markdocs_core::model::fence_info_of_raw(&raw)
        } else {
            None
        };
        b.source = Some(raw.clone());
        // 嵌套层数：和 core 的 `from_markdown` 保持一致，漏了它界面就平级
        b.indent = if kind == BlockKind::Quote {
            inline::quote_depth(&raw).saturating_sub(1)
        } else {
            inline::indent_level(&raw)
        };
        // 行内图片：读文件头拿尺寸，排版才能留出正确的高度
        if !inl.images.is_empty() {
            b.images = inl
                .images
                .into_iter()
                .map(|mut im| {
                    im.size = image_size(&im.url, base_dir, scale);
                    im
                })
                .collect();
        }
        // 图片块：读文件头拿到原始像素尺寸，排版才能保持比例
        if kind == BlockKind::Image {
            if let Some((w, h)) = image_size(&b.text, base_dir, scale) {
                b = b.with_image(w, h);
            }
        }
        doc.blocks.push(b);
    }
    if doc.blocks.is_empty() {
        doc.push(BlockKind::Paragraph, "");
    }
    doc
}

fn main() {
    // 第一件事：声明 Per-Monitor V2 DPI 感知。晚于开窗就没用了——
    // 不声明的话 200% 屏上整个界面会被当成 1.0 缩放画一遍，看起来就是「放大一倍 + 右侧被切」。
    window_chrome::init_dpi();
    // 两个只动注册表的开关：做完就退，不用起窗口
    // `--take-over` 额外做一件事：删掉 UserChoice（系统用它记「.md 默认给谁」）。
    // 那个键带系统哈希、写不进去，但**删掉**是允许的——删了之后系统就退回看
    // HKCU\Software\Classes\.md，也就是我们的 ProgID。代价是会顶掉原来那个默认程序，
    // 所以不放在 --register 里默认干，得用户自己点名要。
    let argv: Vec<String> = std::env::args().skip(1).collect();
    console::attach_parent_for_cli(&argv);
    if argv
        .iter()
        .any(|a| a == "--register" || a == "--unregister")
    {
        let result = if argv.iter().any(|a| a == "--register") {
            let r = register_extension();
            if r.is_ok() && argv.iter().any(|a| a == "--take-over") {
                r.map(|msg| format!("{msg}\n{}", take_over_extension()))
            } else {
                r
            }
        } else {
            unregister_extension()
        };
        match result {
            Ok(msg) => println!("{msg}"),
            Err(e) => {
                eprintln!("失败：{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    // 已经有一个实例在跑：把文件递过去自己退出（双击第二个 md 不该再开一个窗口）
    let files: Vec<String> = argv
        .iter()
        .filter(|a| !a.starts_with("--"))
        .cloned()
        .collect();
    if forward_to_running_instance(&files) {
        return;
    }
    // 闭包跑在 'static 上，不能借 `files`；这里只用到「有没有带文件」这一个 bool
    let _ = files;
    // 主题、字号、行距、语法标记：命令行环境变量优先（截图取证用），否则读上次的选择
    let saved = ui_load();
    // 主题偏好：新文件有 `mode=`；老文件只有 `dark=0/1`，按它推成 light / dark
    match &saved.theme_mode {
        Some(m) => theme::set_mode(theme::ThemeMode::parse(m)),
        None => {
            if let Some(d) = saved.dark {
                theme::set_mode(if d {
                    theme::ThemeMode::Dark
                } else {
                    theme::ThemeMode::Light
                });
            }
        }
    }
    match std::env::var("MARKDOCS_DARK") {
        Ok(v) => DARK_MODE.store(v != "0", Ordering::Relaxed),
        Err(_) => {
            if saved.theme_mode.is_none() {
                if let Some(d) = saved.dark {
                    DARK_MODE.store(d, Ordering::Relaxed);
                }
            }
        }
    }
    if let Ok(v) = std::env::var("MARKDOCS_FONT") {
        if let Ok(f) = v.trim().parse::<f32>() {
            set_fs(f.clamp(FONT_MIN, FONT_MAX));
        }
    } else if let Some(f) = saved.font {
        set_fs(f);
    }
    if let Some(r) = saved.ratio {
        set_line_ratio(r);
    }
    if let Some(m) = saved.markup_always {
        set_markup_always(m);
    }
    // 更新源偏好（`ui.txt` 的 `source=`）：只影响清单的尝试顺序，见 `update::manifest_urls`
    if let Some(src) = &saved.update_source {
        update::set_source_pref(src);
    }
    // 用户点过的「跳过本版」：重启后仍然跳过，直到他取消
    update::set_skip_version(saved.skip_update.as_deref());
    // 「启动时自动检查更新」：老文件没这一项就当开着（默认体验优先，用户能在设置里关掉）
    update::set_auto_check(saved.auto_update.unwrap_or(true));
    // 左侧两块面板：默认都展开，之后记住用户最后一次的样子
    persist::set_nav_open(saved.nav_open.unwrap_or(true));
    // 标题自动编号：默认关（编号是装饰，不是默认观感）
    persist::set_heading_numbers(saved.heading_numbers.unwrap_or(false));
    // 外置主题：先把目录和示例备好，再把上次选的那套装回去（都没有就用内置配色）
    theme_file::seed_example();
    if let Some(t) = &saved.theme {
        theme_file::restore(t);
    }
    theme::refresh();
    // 语言包：目录和示例先备好，再把上次选的语言装回去（默认中文）
    i18n::seed_example();
    let _ = i18n::set_lang(saved.lang.as_deref());
    // kit 的图标（下拉的 chevron、对话框的叉号等）走它自己的 asset source，不挂就整块空白；
    // 我们的 `Assets` 只多挂一枚更新图标，其余照样透传给它
    application()
        .with_assets(assets::Assets)
        .run(|cx: &mut App| {
            // 底座对齐 DbGlass：主题、图标、默认键位、Tooltip 计时都由 gpui-kit 提供。
            // 顺序必须在第一帧之前，否则 Root 里的组件拿不到 Theme。
            gpui_kit::init(cx);
            load_cjk_font(cx);

            let arg = std::env::args().nth(1);
            let arg_path = arg.as_ref().map(std::path::PathBuf::from);
            // 会话恢复：没有命令行文件、也没在造调试标签时，把上次开着的标签找回来。
            // （`MARKDOCS_NO_RESTORE=1` 关掉它，截图取证时才不会带上别人的历史）
            let had_files = std::env::args().skip(1).any(|a| !a.starts_with("--"));
            let restore: Option<(Vec<std::path::PathBuf>, usize)> = if !had_files
                && std::env::var("MARKDOCS_TABS").is_err()
                && std::env::var("MARKDOCS_NO_RESTORE").is_err()
            {
                let (f, a) = session_load();
                if f.is_empty() { None } else { Some((f, a)) }
            } else {
                None
            };
            // 按项目恢复现场：带文件启动（双击某一章）时，把这本书上次开着的其它标签补回来。
            // 不带文件启动仍走全局 session；`MARKDOCS_NO_RESTORE=1` 统一关掉。
            let proj_restore: Option<(Vec<std::path::PathBuf>, usize)> = if restore.is_none()
                && std::env::var("MARKDOCS_TABS").is_err()
                && std::env::var("MARKDOCS_NO_RESTORE").is_err()
            {
                arg_path
                    .as_ref()
                    .and_then(|p| markdocs_core::project::project_root_for(p))
                    .and_then(|root| {
                        let (f, a) = project_session_load(&root);
                        if f.is_empty() { None } else { Some((f, a)) }
                    })
            } else {
                None
            };

            // 启动参数走与「打开文件」同一套逻辑：Word/PDF/HTML 先转 Markdown，
            // 落盘目标换成同名 .md（以前这里直接 read_to_string，二进制文件读不出就
            // 退回示例文档，Ctrl+S 会把示例文档写回原文件——踩过这个坑）
            let (source, path, start_note) =
                match arg_path.as_ref().and_then(|p| load_source(p).ok()) {
                    Some((src, target, note, assets)) => {
                        let extra = write_assets(&target, &assets);
                        let note = if note.is_empty() {
                            None
                        } else {
                            Some(format!(
                                "{note}{extra}：按 Ctrl+S 保存为 {}",
                                target
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_default()
                            ))
                        };
                        (src, Some(target), note)
                    }
                    // 不带文件启动就是一张空白文档：示例稿只在 `MARKDOCS_SAMPLE=1` 时加载，
                    // 免得每天打开编辑器都先看到一段不认识的字。
                    None => (
                        if std::env::var("MARKDOCS_SAMPLE").is_ok() {
                            sample_document()
                        } else {
                            String::new()
                        },
                        None,
                        None,
                    ),
                };
            let title = match &path {
                Some(p) => format!(
                    "MarkDocs — {}",
                    p.file_name().unwrap_or_default().to_string_lossy()
                ),
                None => "MarkDocs — 未命名".to_string(),
            };

            // 键位来自 `keymap` 表：先读盘上用户改过的（`%APPDATA%\MarkDocs\keymap.txt`），
            // 再整表注册一次。设置页改键后走同一个 `keymap::bind_all` 立即生效。
            keymap::load();
            keymap::bind_all(cx);

            // 上次关窗的几何若仍落在某块屏的可见区内就还原，否则最大化打开。
            let (window_bounds, display_id) =
                persist::startup_window_bounds(persist::ui_load().window, cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(window_bounds),
                    display_id,
                    // 自绘标题栏：系统标题栏与边框整块让给我们画（菜单、标签、窗口按钮共用一行 40px）。
                    // 代价是 Windows 上要自己补四边缩放热区，见 `window_chrome::install_resize`。
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some(title.clone().into()),
                        appears_transparent: true,
                        traffic_light_position: None,
                    }),
                    ..Default::default()
                },
                move |window, cx| {
                    window_chrome::install_resize(window);
                    let base_dir = path
                        .as_ref()
                        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                        .or_else(|| std::env::current_dir().ok());
                    let mut editor =
                        build_editor(window, &source, base_dir.as_deref(), path.as_deref());
                    // 调试入口：MARKDOCS_DIRTY=1 让文档一启动就是「已改动」状态，
                    // 用来验证关窗确认层（正常路径要真敲键盘才会变脏）。
                    if std::env::var("MARKDOCS_DIRTY").is_ok() {
                        editor.revision += 1;
                    }
                    // 调试入口：MARKDOCS_READONLY=1 启动即只读，配合 APPEND
                    // 可以验「闸真的拦住了」——文件内容不变才是对的
                    if std::env::var("MARKDOCS_READONLY").is_ok() {
                        editor.read_only = true;
                    }
                    // 调试入口：MARKDOCS_APPEND="文本" 光标移到全文末尾再输入，
                    // 验证大文件「尾部追加只补新尾巴」的区间写
                    if let Ok(t) = std::env::var("MARKDOCS_APPEND") {
                        let n = editor.doc.blocks.len().saturating_sub(1);
                        let end = editor.doc.blocks[n].text.len();
                        editor.set_caret(n, end);
                        editor.insert_text(&t);
                    }
                    // 调试入口：MARKDOCS_CARET="块序号:字节偏移" 可把光标直接放到指定位置。
                    // 行内图片后面的光标位置没法用合成按键验证（抢不到前台），
                    // 用它就能截图取证。
                    if let Ok(spec) = std::env::var("MARKDOCS_CARET") {
                        if let Some((b, o)) = spec.split_once(':') {
                            if let (Ok(b), Ok(o)) =
                                (b.trim().parse::<usize>(), o.trim().parse::<usize>())
                            {
                                if let Some(blk) = editor.doc.blocks.get(b) {
                                    let at = o.min(blk.text.len());
                                    editor.set_caret(b, at);
                                }
                            }
                        }
                    }
                    // 调试入口：MARKDOCS_SCROLL="像素" 直接滚一段。滚轮/滚动条都
                    // 抢不到前台，要截「第二屏、第三屏」只能这样取证。
                    if let Ok(spec) = std::env::var("MARKDOCS_SCROLL") {
                        if let Ok(v) = spec.trim().parse::<f64>() {
                            editor.scroll_by(v);
                        }
                    }
                    let view = cx.new(|cx| MarkDocs {
                        editor,
                        focus_handle: cx.focus_handle(),
                        last_bounds: None,
                        last_caret: None,
                        tw_block: None,
                        selecting: false,
                        sel_anchor: None,
                        path: path.clone(),
                        status: start_note.clone(),
                        saved_rev: 0,
                        title_cache: title.clone(),
                        images: HashMap::new(),
                        image_budget: IMAGE_DECODE_PER_FRAME,
                        image_pending: Vec::new(),
                        base_dir: base_dir.clone(),
                        disk_text: path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()),
                        pending_close: std::env::var_os("MARKDOCS_CLOSE_PROMPT").is_some(),
                        open_confirm: false,
                        pending_open: None,
                        close_after_save_as: false,
                        tab_drop_hint: None,
                        opened_dialog: None,
                        force_close: false,
                        search_open: false,
                        palette: palette::Palette::default(),
                        cmd: command::CommandPalette::default(),
                        search_query: String::new(),
                        search_hits: Vec::new(),
                        search_cur: 0,
                        search_case: false,
                        search_whole_word: false,
                        search_regex: false,
                        replace_open: false,
                        replace_with: String::new(),
                        rename_open: false,
                        rename_buf: String::new(),
                        rename_input: None,
                        rename_submit: false,
                        replace_focus: 0,
                        projfind: projfind::ProjFind::default(),
                        task_boxes: Vec::new(),
                        col_grips: Vec::new(),
                        col_hover: None,
                        book_check_open: false,
                        link_info_cache: None,
                        disk_diff_open: false,
                        diff_view: None,
                        asset_gc_open: false,
                        col_drag: None,
                        col_dbl: None,
                        fold_boxes: Vec::new(),
                        lang_boxes: Vec::new(),
                        lang_menu: None,
                        image_fail_boxes: Vec::new(),
                        ctx_menu: None,
                        // MARKDOCS_OUTLINE_FILTER="词"：直接带着过滤词把侧栏摆出来
                        outline_filter: std::env::var("MARKDOCS_OUTLINE_FILTER")
                            .unwrap_or_default(),
                        outline_filter_on: false,
                        outline_scroll_rows: 0.0,
                        recent: recent_load(),
                        // 不带文件启动就进一张空白文档：Typora 之类编辑器的默认行为，
                        // 打开旧稿走 `Ctrl+Shift+R`（不再一启动就把浮层糊在正文上）。
                        // `MARKDOCS_RECENT=1` 可把浮层拉回来，方便截最近列表。
                        show_recent: path.is_none()
                            && std::env::var("MARKDOCS_RECENT")
                                .map(|v| v == "1")
                                .unwrap_or(false)
                            && !recent_load().is_empty(),
                        tabs: vec![None],
                        active_tab: 0,
                        settings_tab: match std::env::var("MARKDOCS_SETTINGS_TAB")
                            .unwrap_or_default()
                            .as_str()
                        {
                            "shortcuts" => settings::SettingsTab::Shortcuts,
                            "about" => settings::SettingsTab::About,
                            _ => settings::SettingsTab::default(),
                        },
                        // 设置窗默认不开；MARKDOCS_SETTINGS=1 的启动钩子在 main() 里开它
                        settings_window: None,
                        disk_seen: path
                            .as_ref()
                            .and_then(|p| mtime_of(p).map(|m| (p.clone(), m))),
                        confirm_overwrite: false,
                        draft_last: None,
                        auto: AutoSave::default(),
                        word_cache: (u64::MAX, 0),
                        menu_open: false,
                        theme_menu: false,
                        open_group: None,
                        open_submenu: None,
                        export_panel_open: std::env::var("MARKDOCS_EXPORT_PANEL")
                            .map(|v| v == "1")
                            .unwrap_or(false),
                        history_open: false,
                        history_preview: false,
                        history_rows: Vec::new(),
                        nav_open: std::env::var("MARKDOCS_NAV")
                            .map(|v| v != "0")
                            .unwrap_or_else(|_| persist::nav_open()),
                        nav_pane: std::env::var("MARKDOCS_NAV_PANE")
                            .ok()
                            .and_then(|v| v.parse::<u8>().ok())
                            .map(|p| p.min(1))
                            .unwrap_or_else(persist::nav_pane),
                        project_root: None,
                        project_title: String::new(),
                        nav_resizing: false,
                        nav_nodes: Vec::new(),
                        project_words: 0,
                        project_words_at: None,
                    });
                    // Shift+方向键扩选：在键位派发之前拦下来，用事件自带的修饰键判断，
                    // 不依赖键位表里 `shift-*` 这类组合的匹配结果。
                    {
                        let v = view.clone();
                        cx.intercept_keystrokes(move |ev, window, cx| {
                            let k = &ev.keystroke;
                            if !k.modifiers.shift
                                || k.modifiers.control
                                || k.modifiers.alt
                                || k.modifiers.platform
                            {
                                return;
                            }
                            let step = match k.key.as_str() {
                                "left" => -1,
                                "right" => 1,
                                "up" => -2,
                                "down" => 2,
                                _ => return,
                            };
                            let moved = v.update(cx, |this, cx| {
                                if !this.focus_handle.is_focused(window) {
                                    return false;
                                }
                                match step {
                                    -1 => this.editor.move_left(true),
                                    1 => this.editor.move_right(true),
                                    d => this.editor.move_vertical(d / 2, true),
                                }
                                cx.notify();
                                true
                            });
                            if moved {
                                cx.stop_propagation();
                            }
                        })
                        .detach();
                    }
                    // 启动即探测项目根并写一次会话：只开一个文件时也要留痕，
                    // 否则「开一个文件 → 关掉 → 再双击 exe」这条最常见的路径恢复不出来
                    view.update(cx, |v, _| {
                        v.sync_project();
                        v.save_session();
                        // MARKDOCS_SOURCE=1：启动就进整篇源码模式（截图 / 冒烟用）
                        // =2：进源码再切回来，验一遍来回对位
                        match std::env::var("MARKDOCS_SOURCE")
                            .unwrap_or_default()
                            .as_str()
                        {
                            "1" => v.enter_source_mode(),
                            "2" => {
                                v.enter_source_mode();
                                v.leave_source_mode();
                            }
                            _ => {}
                        }
                    });
                    // 崩溃恢复：上次异常退出留下的脏内容，作为标签恢复。
                    // 不弹窗问「要不要恢复」——内容直接摆在那儿，用户看一眼就知道该怎么办；
                    // 保存成功后 `save_to` 会自己删掉草稿。
                    let pending_drafts = drafts::list();
                    let n_drafts = pending_drafts.len();
                    for (orig, text) in pending_drafts {
                        let ed = build_editor(window, &text, orig.parent(), None);
                        let n = n_drafts;
                        view.update(cx, |v, _| {
                            let doc = Doc {
                                editor: ed,
                                path: Some(orig.clone()),
                                saved_rev: 0,
                                base_dir: orig.parent().map(|d| d.to_path_buf()),
                                disk_text: None,
                            };
                            if v.path.is_none() && v.editor.revision == v.saved_rev {
                                v.editor = doc.editor;
                                v.path = doc.path;
                                v.base_dir = doc.base_dir;
                                v.saved_rev = 0;
                                v.images.clear();
                                v.image_pending.clear();
                            } else {
                                let cur = v.swap_active(doc);
                                v.tabs[v.active_tab] = Some(cur);
                                v.tabs.push(None);
                                v.active_tab = v.tabs.len() - 1;
                            }
                            v.status = Some(format!("已恢复 {n} 份未保存草稿 · Ctrl+S 保存"));
                        });
                    }
                    // 调试入口：MARKDOCS_GOTO="块号" 直接跳到某块并把它滚到视口顶。
                    // 大文档「首屏 + 后台补齐」的跳转定位（`ensure_laid_out`）靠它取证。
                    if let Ok(spec) = std::env::var("MARKDOCS_GOTO") {
                        if let Ok(idx) = spec.trim().parse::<usize>() {
                            view.update(cx, |v, cx| {
                                let idx = idx.min(v.editor.doc.blocks.len().saturating_sub(1));
                                v.editor.set_caret(idx, 0);
                                v.editor.ensure_laid_out(idx);
                                let top = v.editor.layout.y_of(idx);
                                v.editor.scroll = top;
                                cx.notify();
                            });
                        }
                    }
                    // 调试入口：MARKDOCS_TABS="a.md,b.md" 把这几份文件额外开成标签
                    // （物理按键注入在本机抢不到前台，没法用 Ctrl+N 造多标签场景截图）
                    if let Ok(spec) = std::env::var("MARKDOCS_TABS") {
                        let base = std::env::current_dir().ok();
                        for name in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                            let p = match base.as_ref() {
                                Some(b) => b.join(name),
                                None => std::path::PathBuf::from(name),
                            };
                            view.update(cx, |v, cx| v.open_path(&p, window, cx));
                        }
                    }
                    // 恢复上次会话：先打开第一个（会替换掉刚建的空白文档），其余开成标签
                    if let Some((files, active)) = restore {
                        for f in &files {
                            view.update(cx, |v, cx| v.open_path(f, window, cx));
                        }
                        view.update(cx, |v, cx| {
                            v.switch_tab(active.min(v.tabs.len().saturating_sub(1)));
                            cx.notify();
                        });
                    }
                    // 按项目恢复现场：补开这本书上次开着、但不在本次启动参数里的标签
                    if let Some((files, _active)) = proj_restore {
                        let current = view.read(cx).path.clone();
                        let plan = tab::project_restore_plan(&files, current.as_deref());
                        for f in &plan {
                            view.update(cx, |v, cx| v.open_path(f, window, cx));
                        }
                    }
                    // 调试入口：MARKDOCS_ACTIVE=0 启动后切到第 N 个标签
                    // （点标签栏需要真实鼠标，合成事件在本机打不到 GPUI 窗口）
                    if let Ok(spec) = std::env::var("MARKDOCS_ACTIVE") {
                        if let Ok(i) = spec.trim().parse::<usize>() {
                            view.update(cx, |v, cx| {
                                v.switch_tab(i);
                                cx.notify();
                            });
                        }
                    }
                    // 调试入口：MARKDOCS_CLOSE=1 启动后关掉当前标签（对应 Ctrl+W）
                    if std::env::var("MARKDOCS_CLOSE")
                        .map(|v| v == "1")
                        .unwrap_or(false)
                    {
                        view.update(cx, |v, cx| v.close_tab(window, cx));
                    }
                    // 调试入口：MARKDOCS_DEBUG_UPDATE=available|downloading|uptodate 把更新阶段摆成
                    // 指定样子——「标题栏 ⚙ 圆点」「关于页进度条」这类界面要有新版本才看得见，
                    // 而真去查一次更新既慢又不一定这会儿真有新版（不联网、不真下载）。
                    // 放在 SETTINGS 之前：设置窗一开就得看到摆好的状态。
                    update::apply_debug_env();
                    // MARKDOCS_SETTINGS=1 启动就把设置窗拉起来：和点标题栏 `⚙` 同一条 `open_settings`。
                    // （要直达某一页用 `MARKDOCS_SETTINGS_TAB=about`，那一项在构造视图时就读了。）
                    if std::env::var("MARKDOCS_SETTINGS")
                        .map(|v| v == "1")
                        .unwrap_or(false)
                    {
                        view.update(cx, |v, cx| v.open_settings(window, cx));
                    }
                    // 命令行里带了不止一个文件（选中一堆 .md 拖到 exe 上就是这样）：
                    // `arg_path` 只认第一个，剩下的在这里补开成标签，别让用户以为只支持一个。
                    {
                        let extras: Vec<std::path::PathBuf> = std::env::args()
                            .skip(1)
                            .filter(|a| !a.starts_with("--"))
                            .skip(1)
                            .map(std::path::PathBuf::from)
                            .collect();
                        if !extras.is_empty() {
                            view.update(cx, |v, cx| {
                                for p in extras {
                                    v.open_path(&p, window, cx);
                                }
                                cx.notify();
                            });
                        }
                    }
                    // 单实例：起一个后台监听线程，收别的实例递过来的文件路径。
                    // 收到的路径先落进全局队列，由 `render` 每帧取走——只有那里
                    // 同时拿得到 `Window` 和 `Context`，`open_path` 才建得出编辑器。
                    serve_instance_queue(incoming_queue());
                    // 队列里有东西就叫醒窗口：窗口最小化或屏幕锁着时 GPUI 不会重绘，
                    // 只靠 render 消费会让「双击第二个文件」看起来像没反应。
                    {
                        let wake_view = view.clone();
                        cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                            loop {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(200))
                                    .await;
                                if has_incoming() {
                                    wake_view.update(cx, |_v, cx| cx.notify());
                                }
                            }
                        })
                        .detach();
                    }
                    // 远程图是后台线程抓的：这里每 200ms 收一次战果，塞进缓存再叫醒窗口。
                    // 为什么不用每帧轮询：没抓完时每帧重绘等于空转，白烧 CPU。
                    {
                        let img_view = view.clone();
                        cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                            // 上次看到的「更新阶段 + 下载进度」。变一次就叫醒设置窗一帧：
                            // 设置是**独立窗口**，主窗重绘不会带上它，进度条不然就是一格不动的死图。
                            let mut last_update = (update::phase(), update::progress());
                            loop {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(200))
                                    .await;
                                let done = image::take_remote_done();
                                let busy = image::remote_busy();
                                // 自更新线程丢过来的话（检查中 / 下好了 / 失败）搬到状态栏
                                if let Some(msg) = update::take_message() {
                                    img_view.update(cx, |v, cx| {
                                        v.status = Some(msg);
                                        cx.notify();
                                    });
                                }
                                // 更新进度动了：设置窗「关于」页的进度条 / 状态行要跟着走
                                {
                                    let now = (update::phase(), update::progress());
                                    if now != last_update {
                                        last_update = now;
                                        img_view.update(cx, |v, cx| {
                                            if let Some(handle) = v.settings_window.as_ref() {
                                                let _ = handle.update(cx, |_, _, cx| cx.notify());
                                            }
                                        });
                                    }
                                }
                                // 冷却到期：主动要一帧，让 image_for 顺手重试
                                //（没人动键盘鼠标时 GPUI 不会自己重绘，图就永远回不来）
                                if image::retry_due() && !busy {
                                    img_view.update(cx, |_v, cx| cx.notify());
                                }
                                // 停手 400ms 后把刚打的标记（`**`、`` ` ``、`# `）收进样式：
                                // 没人动键盘鼠标时 GPUI 不会给帧，所以靠这个 200ms 的轮询
                                // 兜底叫醒一次，打完字不用点别处就变渲染态
                                img_view.update(cx, |v, cx| {
                                    let before = v.editor.revision;
                                    v.editor.settle_idle(std::time::Duration::from_millis(400));
                                    if v.editor.revision != before {
                                        cx.notify();
                                    }
                                });
                                if done.is_empty() && !busy {
                                    continue;
                                }
                                img_view.update(cx, |v, cx| {
                                    for (url, got) in done {
                                        // 失败不写缓存：冷却过去或点了「重试」还要能再抓
                                        if got.is_some() {
                                            v.images.insert(url, got);
                                        }
                                    }
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                    }
                    // 自动通道：`MARKDOCS_UPDATE_CHECK=1` 或 `ui.txt` 里 `update=1` 时后台静静查一次，
                    // 有新版本只更新状态栏，不弹窗、不打断写作。
                    // `MARKDOCS_DEBUG_UPDATE` 摆好的状态优先：那条通道是给截图验收用的，
                    // 启动后真查一次会把摆好的「有新版本 / 正在下载」当场覆盖掉。
                    if !update::debug_override() && update::auto_check_enabled() {
                        update::begin_check_delayed();
                    }
                    // 调试入口：MARKDOCS_UPLOAD=1 启动后跑一次「本地图 → PicGo」。
                    // 菜单点击在本机不好模拟，验证上传链路只能走这个入口。
                    // 放在 SAVE 之前：这样才能一次跑完「上传 → 落盘」，直接看文件里链接换没换。
                    if std::env::var("MARKDOCS_UPLOAD")
                        .map(|v| v == "1")
                        .unwrap_or(false)
                    {
                        view.update(cx, |v, cx| v.upload_images(cx));
                    }
                    // 调试入口：MARKDOCS_SAVE=1 启动后立刻保存一次（对应 Ctrl+S）。
                    // Ctrl+S 的物理按键路径在本机抢不到前台，验证「导入后落成同名 .md」只能走这里。
                    if std::env::var("MARKDOCS_SAVE")
                        .map(|v| v == "1")
                        .unwrap_or(false)
                    {
                        view.update(cx, |v, cx| {
                            if let Some(p) = v.path.clone() {
                                v.save_to(p);
                                cx.notify();
                            }
                        });
                    }
                    // 调试入口：MARKDOCS_PROJREPLACE="查询|替换为" 启动即打开项目替换面板
                    // 并扫一遍（物理按键抢不到前台时，验证面板布局只能走这里）
                    if let Ok(spec) = std::env::var("MARKDOCS_PROJREPLACE") {
                        let (q, w) = spec.split_once('|').unwrap_or((spec.as_str(), ""));
                        let q = q.to_string();
                        let w = w.to_string();
                        view.update(cx, |v, cx| {
                            v.project_replace(&ProjectReplace, window, cx);
                            v.search_query = q;
                            v.replace_with = w;
                            v.replace_focus = 1;
                            v.refind();
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_OUTLINE_FOLD="0,3" 预折叠大纲里的这几行所在节
                    if let Ok(spec) = std::env::var("MARKDOCS_OUTLINE_FOLD") {
                        view.update(cx, |v, cx| {
                            let rows = v.outline_rows();
                            for s in spec.split(',') {
                                if let Ok(i) = s.trim().parse::<usize>() {
                                    if let Some((idx, _, _)) = rows.get(i) {
                                        v.editor.toggle_section_fold(*idx);
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_IME="zhong" 启动即进入输入法组合态。
                    // 本机没法真的敲拼音（物理按键进不来、也调不动系统输入法），
                    // 组合态长什么样只能靠这个入口截图。
                    if let Ok(spec) = std::env::var("MARKDOCS_IME") {
                        if !spec.is_empty() {
                            view.update(cx, |v, cx| {
                                v.editor.compose(&spec);
                                cx.notify();
                            });
                        }
                    }
                    // 调试入口：MARKDOCS_ESC=1 启动后按一次 Esc。
                    // 抢不到前台就没法真按键，组合态的「Esc 只取消拼音」只能这样验。
                    if std::env::var("MARKDOCS_ESC")
                        .map(|v| v == "1")
                        .unwrap_or(false)
                    {
                        view.update(cx, |v, cx| v.escape(&Escape, window, cx));
                    }
                    // 调试入口：MARKDOCS_ZOOM="+3" / "-2" / "0" 启动后就走一遍缩放动作
                    // （Ctrl+= 这类键位在本机抢不到前台，只能这样验「改字号后真的重排了」）
                    if let Ok(spec) = std::env::var("MARKDOCS_ZOOM") {
                        if let Ok(delta) = spec.trim().parse::<f32>() {
                            view.update(cx, |v, cx| {
                                if delta.abs() < 0.01 {
                                    v.zoom_to(FONT_SIZE, cx);
                                } else {
                                    v.zoom_by(delta, cx);
                                }
                            });
                        }
                    }
                    // 调试入口：MARKDOCS_SEL="1:0:40" 设置一段选区（块:起字节:止字节）。
                    // 物理拖选进不来，选区高亮只能这样看
                    if let Ok(spec) = std::env::var("MARKDOCS_SEL") {
                        let parts: Vec<&str> = spec.split(':').collect();
                        if parts.len() == 3 {
                            if let (Ok(b), Ok(f), Ok(t)) = (
                                parts[0].parse::<usize>(),
                                parts[1].parse::<usize>(),
                                parts[2].parse::<usize>(),
                            ) {
                                view.update(cx, |v, cx| {
                                    v.editor.anchor =
                                        Some(markdocs_core::Caret { block: b, byte: f });
                                    v.editor.caret = markdocs_core::Caret { block: b, byte: t };
                                    cx.notify();
                                });
                            }
                        }
                    }
                    // 调试入口：MARKDOCS_FOLD="0,3" 启动即折叠这些代码块（鼠标点击注入不进来，
                    // 折叠态只能这样截图）；MARKDOCS_LANG="0=rust,2=sql" 启动即给这些块换语言
                    if let Ok(spec) = std::env::var("MARKDOCS_FOLD") {
                        view.update(cx, |v, cx| {
                            for part in spec.split(',') {
                                let part = part.trim();
                                if part == "code" {
                                    // 所有代码块都折：不用猜块序号
                                    for i in 0..v.editor.doc.blocks.len() {
                                        v.editor.toggle_fold(i);
                                    }
                                } else if let Ok(idx) = part.parse::<usize>() {
                                    v.editor.toggle_fold(idx);
                                }
                            }
                            v.save_folds();
                            cx.notify();
                        });
                    }
                    if let Ok(spec) = std::env::var("MARKDOCS_LANG") {
                        view.update(cx, |v, cx| {
                            for part in spec.split(',') {
                                if let Some((idx, name)) = part.split_once('=') {
                                    if let Ok(idx) = idx.trim().parse::<usize>() {
                                        let name = name.trim();
                                        let name = if name.is_empty() || name == "-" {
                                            None
                                        } else {
                                            Some(name)
                                        };
                                        v.editor.set_fence_lang(idx, name);
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_COLW="1.8" 把第一张表首列拉宽 1.8 倍、末列补差
                    // （鼠标拖动注入不进来，覆盖后的绘制只能这样截）
                    if let Ok(spec) = std::env::var("MARKDOCS_COLW") {
                        if let Ok(f) = spec.trim().parse::<f32>() {
                            view.update(cx, |v, cx| {
                                let idx = v
                                    .editor
                                    .doc
                                    .blocks
                                    .iter()
                                    .position(|b| b.kind == BlockKind::Table);
                                let Some(idx) = idx else {
                                    return;
                                };
                                let block = &v.editor.doc.blocks[idx];
                                let base = v
                                    .editor
                                    .layout
                                    .get(idx, block)
                                    .table
                                    .as_ref()
                                    .map(|t| t.col_w.clone());
                                if let Some(mut w) = base {
                                    let pair = w[0] + w[w.len() - 1];
                                    w[0] = (w[0] * f).min(pair - COL_MIN);
                                    let last = w.len() - 1;
                                    w[last] = pair - w[0];
                                    v.editor.layout.set_col_widths(idx, w, &v.editor.doc.blocks);
                                    cx.notify();
                                }
                            });
                        }
                    }
                    // 调试入口：MARKDOCS_CMD="表格" 启动即开命令面板并预填过滤词
                    if let Ok(q) = std::env::var("MARKDOCS_CMD") {
                        view.update(cx, |v, cx| {
                            v.cmd.toggle();
                            if !q.is_empty() {
                                v.cmd.push(&q);
                            }
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_LANG_MENU="4" 直接把语言菜单摆在某块上（鼠标点不出来）
                    if let Ok(spec) = std::env::var("MARKDOCS_LANG_MENU") {
                        if let Ok(idx) = spec.trim().parse::<usize>() {
                            view.update(cx, |v, cx| {
                                v.lang_menu = Some(idx);
                                cx.notify();
                            });
                        }
                    }
                    // 调试入口：MARKDOCS_EXPORT="out.html" 启动就按 Ctrl+Shift+E 那条路导出
                    // （另存为对话框没法自动确认，所以绕开 prompt 直接写盘）
                    if let Ok(target) = std::env::var("MARKDOCS_EXPORT") {
                        view.update(cx, |v, cx| {
                            let stem = v
                                .path
                                .as_ref()
                                .and_then(|p| p.file_stem())
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_else(|| "未命名".to_string());
                            let html = markdocs_core::export::to_html(&v.editor.doc, &stem);
                            v.status = Some(match std::fs::write(&target, html) {
                                Ok(_) => format!("已导出 HTML → {target}"),
                                Err(e) => format!("导出失败：{e}"),
                            });
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_EXPORT_PDF="out.pdf" 启动就把整本打印版转成 PDF
                    // （导出对话框没法自动确认，验证 PDF 管线只能走这条直写盘的路）
                    if let Ok(target) = std::env::var("MARKDOCS_EXPORT_PDF") {
                        view.update(cx, |v, cx| {
                            v.status = Some(match v.export_pdf_to(std::path::Path::new(&target)) {
                                Ok(bytes) => format!(
                                    "已导出 PDF → {target}（{:.1} MB）",
                                    bytes as f64 / (1024.0 * 1024.0)
                                ),
                                Err(e) => format!("导出失败：{e}"),
                            });
                            cx.notify();
                        });
                    }
                    // 带文件启动也算「打开过」，记进最近列表
                    view.update(cx, |v, _| {
                        if let Some(p) = v.path.clone() {
                            recent_touch(&mut v.recent, &p);
                        }
                    });
                    // 关窗拦截：脏文档先弹确认层，不走系统对话框——弹层归视图层画，
                    // 截图和自动化都能验，也不会让平台线程阻塞在我们的回调里。
                    window.on_window_should_close(cx, {
                        let view = view.clone();
                        move |window, cx| view.update(cx, |v, cx| v.should_close(window, cx))
                    });
                    // 首屏：把光标放进第一段
                    window.focus(&view.read(cx).focus_handle.clone(), cx);
                    // 调试入口：MARKDOCS_FIND=关键词 直接打开查找面板并停在第 1 个命中，
                    // 这样截图能取证（物理按键注入抢不到前台，没法可靠触发 Ctrl+F）
                    if let Ok(q) = std::env::var("MARKDOCS_FIND") {
                        view.update(cx, |v, cx| {
                            v.search_open = true;
                            v.search_query = q;
                            v.refind();
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_TOGGLE="2,4" 启动即翻转这些任务块的勾选状态，
                    // 用来给「勾选框渲染态」截图（合成鼠标事件在这台机器上打不到窗口）
                    // 调试入口：MARKDOCS_REPLACE="查找|替换" 启动即打开替换面板
                    // （截图取证用：合成按键在这台机器上抢不到前台）
                    if let Ok(spec) = std::env::var("MARKDOCS_REPLACE") {
                        let (q, w) = spec.split_once('|').unwrap_or((spec.as_str(), ""));
                        view.update(cx, |v, cx| {
                            v.search_open = true;
                            v.replace_open = true;
                            v.replace_focus = 0;
                            v.search_query = q.to_string();
                            v.replace_with = w.to_string();
                            v.refind();
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_PALETTE="词" 启动即打开快速打开面板（空串=只打开）
                    // 用于给 Ctrl+P 面板截图（物理按键注入在这台机器上抢不到前台）
                    if let Ok(q) = std::env::var("MARKDOCS_PALETTE") {
                        view.update(cx, |v, cx| {
                            if let Some(p) = v.path.clone() {
                                v.palette.sync_doc(&p);
                            }
                            v.palette.toggle();
                            if !q.is_empty() {
                                v.palette.push(&q);
                            }
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_BACKLINKS=1 启动即打开反链面板（截图用）
                    if std::env::var("MARKDOCS_BACKLINKS").is_ok() {
                        view.update(cx, |v, cx| {
                            if let Some(p) = v.path.clone() {
                                if !v.palette.ready() {
                                    v.palette.sync_doc(&p);
                                }
                                v.palette.load_backlinks(&p);
                                v.palette.backlinks_open = true;
                            }
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_RENAME=1 启动即打开改名对话框（截图用）
                    if std::env::var("MARKDOCS_RENAME").is_ok() {
                        view.update(cx, |v, cx| {
                            if let Some(p) = v.path.clone() {
                                v.palette.sync_doc(&p);
                            }
                            v.open_rename(&RenameFile, window, cx);
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_MENU="1"（或 file/edit/view/export）启动即展开左上角菜单
                    // （菜单截图用；合成点击在 CI 里打不到真实窗口）
                    if let Ok(spec) = std::env::var("MARKDOCS_MENU") {
                        view.update(cx, |v, cx| {
                            let spec = spec.trim().to_ascii_lowercase();
                            // 菜单已经收成一个 ☰：任何非空值都只是「打开它」
                            v.menu_open = !spec.is_empty() && spec != "0";
                            // 导出现在分两锅：export 展开「导出当前文档」，export2 展开「导出整个项目」
                            if v.menu_open {
                                let which = match spec.as_str() {
                                    "export" | "导出" => Some(0usize),
                                    "export2" | "导出2" => Some(1),
                                    _ => None,
                                };
                                if let Some(n) = which {
                                    // 顺带把「文件」组展开，否则只有 ☰ 那一列，看不到子菜单
                                    v.open_group = Some(0);
                                    v.open_submenu = menu::items(menu::MenuId::File)
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, e)| e.children().is_some())
                                        .nth(n)
                                        .map(|(i, _)| i);
                                }
                            }
                            cx.notify();
                        });
                    }
                    // 调试入口：MARKDOCS_EXPORT_BOOK="输出目录" 启动即按项目整书导出
                    // HTML / DOCX / EPUB / 静态站点四态到 out/{html,docx,epub,site}
                    if let Ok(dir) = std::env::var("MARKDOCS_EXPORT_BOOK") {
                        let out = std::path::PathBuf::from(dir);
                        view.update(cx, |v, cx| {
                            let title = v.export_title();
                            v.status = Some(
                                match book_export::export_all(
                                    v.project_root.as_deref(),
                                    &v.editor.doc,
                                    v.path.as_deref(),
                                    &title,
                                    &out,
                                ) {
                                    Ok(s) => format!(
                                        "已导出 {} 个文件 → {}（{} 处提醒）",
                                        s.files,
                                        s.dir.display(),
                                        s.warnings.len()
                                    ),
                                    Err(e) => format!("导出失败：{e}"),
                                },
                            );
                            cx.notify();
                        });
                    }
                    if let Ok(spec) = std::env::var("MARKDOCS_TOGGLE") {
                        let idxs: Vec<usize> = spec
                            .split(',')
                            .filter_map(|s| s.trim().parse::<usize>().ok())
                            .collect();
                        view.update(cx, |v, cx| {
                            for i in idxs {
                                v.editor.toggle_task(i);
                            }
                            // 截图用的调试改动不该留下脏标记
                            v.saved_rev = v.editor.revision;
                            cx.notify();
                        });
                    }
                    // 把视图挂进 gpui-kit 的 Root：Dialog / Sheet / 通知 / Tooltip 都靠它做宿主。
                    // DbGlass 走 `gpui_kit::open_window`（内部也是这一句），我们保留自绘标题栏，
                    // 所以只手动包一层，不换成 kit 的开窗函数。
                    cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
                },
            )
            .detach_and_log_err(cx);

            cx.activate(true);
        });
}
#[cfg(test)]
mod tests {
    use super::*;

    /// 断链新建：文件名走 `rel`，`a/b` 是子目录，空名不给建，`..` 爬不出起始目录
    #[test]
    fn wiki_new_path_stays_inside_base() {
        let base = std::path::Path::new("/proj");
        assert_eq!(
            MarkDocs::wiki_new_path(base, "笔记").unwrap(),
            base.join("笔记.md")
        );
        assert_eq!(
            MarkDocs::wiki_new_path(base, "笔记.md").unwrap(),
            base.join("笔记.md")
        );
        assert_eq!(
            MarkDocs::wiki_new_path(base, "a/b").unwrap(),
            base.join("a").join("b.md")
        );
        assert!(MarkDocs::wiki_new_path(base, "   ").is_none());
        assert_eq!(
            MarkDocs::wiki_new_path(base, "../x").unwrap(),
            base.join("x.md")
        );
    }

    #[test]
    fn ui_state_roundtrips_through_disk() {
        // 用 MARKDOCS_UI_FILE 指到临时文件，别动用户真实的那份
        let dir = std::env::temp_dir().join(format!("markdocs-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("ui.txt");
        // SAFETY: 单线程测试里设一次，之后不再与其他线程并发读写环境
        unsafe { std::env::set_var("MARKDOCS_UI_FILE", &f) };

        DARK_MODE.store(true, Ordering::Relaxed);
        set_fs(21.0);
        set_line_ratio(1.9);
        set_markup_always(true);
        ui_save();
        let p = ui_load();
        assert_eq!(p.dark, Some(true));
        assert_eq!(p.font, Some(21.0));
        assert_eq!(p.ratio, Some(1.9));
        assert_eq!(p.markup_always, Some(true));

        // 越界值要夹回可调范围，别让手改过的文件把界面搞坏
        std::fs::write(&f, "dark=0\nfont=999\nratio=9\n").unwrap();
        let p = ui_load();
        assert_eq!(p.dark, Some(false));
        assert_eq!(p.font, Some(FONT_MAX));
        assert_eq!(p.ratio, Some(LINE_RATIO_MAX));

        DARK_MODE.store(false, Ordering::Relaxed);
        set_fs(FONT_SIZE);
        set_line_ratio(LINE_RATIO_DEFAULT);
        set_markup_always(false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 大纲：过滤词只留匹配行；当前小节跟着视野顶部走；高亮跑出视口要自动滚。
    #[test]
    fn outline_filter_follow_and_scroll() {
        // 过滤：空串全留，大小写不敏感
        assert!(outline_matches("安装与配置", ""));
        assert!(outline_matches("Install & Setup", "install"));
        assert!(!outline_matches("安装与配置", "install"));

        let rows: Vec<(usize, u8, String)> = vec![
            (0, 1, "一".into()),
            (12, 2, "1.1".into()),
            (30, 2, "1.2".into()),
            (55, 1, "二".into()),
        ];
        // 视野顶部落在 1.2 里：当前小节是 1.2，不是更早的 1.1
        assert_eq!(outline_active(&rows, 40), Some(2));
        // 还在第一个标题之前：没有小节可高亮
        assert_eq!(outline_active(&rows, 0), Some(0));
        assert_eq!(outline_active(&[], 3), None);
    }

    /// 最近列表：同一文件再打开要挪到最前（而不是出现两条），且条数有上限。
    #[test]
    fn recent_touch_dedupes_and_moves_to_front() {
        let dir = std::env::temp_dir().join(format!("markdocs-recent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.md");
        let b = dir.join("b.md");
        std::fs::write(&a, "# a").unwrap();
        std::fs::write(&b, "# b").unwrap();
        // 列表写盘也要指到临时目录，别动用户真实的那份
        let store = dir.join("recent.txt");
        // SAFETY: 同上，单线程测试
        unsafe { std::env::set_var("MARKDOCS_RECENT_FILE", &store) };

        let mut list = Vec::new();
        recent_touch(&mut list, &a);
        recent_touch(&mut list, &b);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].file_name().unwrap(), "b.md");

        // 再打开 a：挪到最前、总数还是 2
        recent_touch(&mut list, &a);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].file_name().unwrap(), "a.md");
        assert_eq!(list[1].file_name().unwrap(), "b.md");

        // 超出上限时砍掉尾部
        for i in 0..RECENT_MAX + 3 {
            let p = dir.join(format!("n{i}.md"));
            std::fs::write(&p, "x").unwrap();
            recent_touch(&mut list, &p);
        }
        assert_eq!(list.len(), RECENT_MAX);
        assert_eq!(
            list[0].file_name().unwrap().to_string_lossy(),
            format!("n{}.md", RECENT_MAX + 2)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
