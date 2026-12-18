// 绘制热路径里 `Vec<(f32, f32, f32, f32, Option<Arc<RenderImage>>)>` 这样的元组就是最直接的
// 表示：拆成 struct 只会多一层字段名、少一点"就地改"的便利；参数多的几个函数同理（都在一个
// 绘制流程里，抽 context 结构体反而要来回传可变引用）。
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

//! MarkDocs 的 GPUI 视图层。
//!
//! 分工：
//! - `markdocs-core` 负责文档模型、排版决策、布局缓存（可单测、可基准）；
//! - 这里只做三件事：把字形的真实宽度喂回核心、把核心排好的行画出来、把平台输入事件转成编辑操作。
//!
//! 这样拆的意义：排版正确性不依赖窗口，能在 CI 里跑；视图层换掉不影响编辑内核。

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    actions, div, fill, font, point, px, quad, relative, rgb, rgba, size, App, BorderStyle, Bounds,
    Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    FocusHandle, Focusable, FontStyle, FontWeight, GlobalElementId, KeyBinding, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, PathBuilder,
    PathPromptOptions, Pixels, Point, RenderImage, ShapedLine, SharedString, StrikethroughStyle,
    Style as GpuiStyle, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WindowBounds,
    WindowOptions,
};
use gpui_platform::application;

use markdocs_core::editor::Editor;
use markdocs_core::inline;
use markdocs_core::layout::{Metrics, Piece};
use markdocs_core::model::{Block, BlockKind, Document, Style as MdStyle};
use markdocs_core::offsets;

mod assoc;
mod book_export;
mod drafts;
mod fonts;
mod image;
mod menu;
mod nav;
mod outline;
mod palette;
mod persist;
mod single;
mod status;
mod tab;
mod theme;
mod util;

use assoc::*;
use fonts::*;
use image::*;
use outline::*;
use persist::*;
use single::*;
use tab::{Doc, TabDrag, TabGhost};
use theme::*;
use util::*;
const LINE_RATIO: f32 = 1.75;
const CONTENT_WIDTH: f32 = 760.0;
const MARGIN: f32 = 48.0;
/// 折行后续行的悬挂缩进（逻辑像素）
const CONT_INDENT: f32 = 18.0;
/// 大纲侧栏宽度（逻辑像素）。打开时正文整体右移，排版宽度相应变窄。
pub(crate) const OUTLINE_W: f32 = 220.0;
/// 大纲每一行的高度与顶部留白
pub(crate) const OUTLINE_ROW_H: f32 = 26.0;
pub(crate) const OUTLINE_TOP: f32 = 28.0;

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
        Replace,
        ReplaceAll,
        Escape,
        Indent,
        Outdent,
        LineStart,
        LineEnd,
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
        ToggleNav,
        ToggleExportPanel,
        ToggleBacklinks,
        RenameFile,
    ]
);

/// 菜单「导出」/ 导出面板里的目标类型
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportJob {
    Html,
    Pdf,
    Docx,
    Epub,
    Site,
    Publish,
}

impl ExportJob {
    fn target(self) -> markdocs_core::export::Target {
        use markdocs_core::export::Target;
        match self {
            ExportJob::Html | ExportJob::Pdf => Target::Html,
            ExportJob::Docx => Target::Docx,
            ExportJob::Epub => Target::Epub,
            ExportJob::Site | ExportJob::Publish => Target::Site,
        }
    }

    fn suggested(self, book: &markdocs_core::export::Book) -> String {
        let stem = book_export::safe_name_of(&book.effective_title());
        match self {
            ExportJob::Html => format!("{stem}.html"),
            ExportJob::Pdf => format!("{stem}-打印页.html"),
            ExportJob::Docx => format!("{stem}.docx"),
            ExportJob::Epub => format!("{stem}.epub"),
            ExportJob::Site | ExportJob::Publish => String::new(),
        }
    }

    fn is_dir(self) -> bool {
        matches!(self, ExportJob::Site | ExportJob::Publish)
    }

    fn ok_verb(self) -> &'static str {
        match self {
            ExportJob::Html => "已导出 HTML",
            ExportJob::Pdf => "已生成打印页（浏览器打印可另存为 PDF）",
            ExportJob::Docx => "已导出 Word",
            ExportJob::Epub => "已导出 EPUB",
            ExportJob::Site => "已生成静态网站",
            ExportJob::Publish => {
                "已生成站点（发布到公网需配置托管服务，当前未配置；文件可直接部署）"
            }
        }
    }
}

struct MarkDocs {
    editor: Editor,
    focus_handle: FocusHandle,
    last_bounds: Option<Bounds<Pixels>>,
    last_caret: Option<Bounds<Pixels>>,
    selecting: bool,
    path: Option<std::path::PathBuf>,
    status: Option<String>,
    /// 上次保存（或打开）时的 `editor.revision`，用来判定「未保存」
    saved_rev: u64,
    /// 上一次设置的窗口标题，避免每帧都调 SetWindowText
    title_cache: String,
    /// 图片缓存：URL → 解码好的位图（失败也缓存 None，避免每帧重试读盘）
    images: HashMap<String, Option<Arc<RenderImage>>>,
    /// 本帧还剩几张图片的解码额度（每次 prepaint 开头重置）
    image_budget: u32,
    /// 排到「下一帧再解」的图片。首屏同时出现多张大图时，
    /// 一次全解码会把首帧拖到几百毫秒，逐帧各解一张既出版面又不阻塞输入
    image_pending: Vec<String>,
    /// 相对路径图片的基准目录（文档所在目录）
    base_dir: Option<std::path::PathBuf>,
    /// 关窗时发现有未保存改动，挂起关闭并弹确认层
    pending_close: bool,
    /// 走完确认流程后置位，第二次 `should_close` 直接放行
    force_close: bool,
    /// Ctrl+F 查找面板是否打开（打开时文本输入改喂查询串，不碰文档）
    search_open: bool,
    search_query: String,
    /// 命中：(块, 起始字节, 结束字节)
    search_hits: Vec<(usize, usize, usize)>,
    /// 当前停在命中列表的第几个
    search_cur: usize,
    /// Ctrl+H 替换面板是否打开（复用查找的命中列表，多一个「替换为」输入）
    replace_open: bool,
    /// Ctrl+Shift+M 改名浮层是否打开（改名后顺手改全库引用）
    rename_open: bool,
    /// 改名浮层里正在输入的新名字（不含 .md）
    rename_buf: String,
    /// 「替换为」文本框的内容
    replace_with: String,
    /// 替换面板里焦点：0 = 查找串，1 = 替换串
    replace_focus: u8,
    /// 任务列表勾选框的命中区域（窗口坐标 → 块序号），每帧 prepaint 时刷新
    task_boxes: Vec<(usize, Bounds<Pixels>)>,
    /// 代码块头部条（整条 = 折叠/展开）的命中区域
    fold_boxes: Vec<(usize, Bounds<Pixels>)>,
    /// 代码块头部左侧语言标签的命中区域（点它换语言）
    lang_boxes: Vec<(usize, Bounds<Pixels>)>,
    /// 语言选择菜单对应的块序号；`None` = 菜单关着
    lang_menu: Option<usize>,
    /// 大纲侧栏是否打开（`Ctrl+Shift+O` 切换）
    outline: bool,
    /// 大纲过滤词（`Ctrl+Shift+L` 进入输入态，Esc 退出；空串 = 不过滤）
    outline_filter: String,
    /// 是否正在往过滤词里打字（此时字符不进文档）
    outline_filter_on: bool,
    /// 大纲列表滚动了几行：跟随正文时自动调整，手动也可由跟随逻辑推回
    outline_scroll_rows: f32,
    /// 最近打开过的文件（新的在前，最多 `RECENT_MAX` 条）
    recent: Vec<std::path::PathBuf>,
    /// 「最近打开」浮层是否显示（`Ctrl+Shift+R` 切换）
    show_recent: bool,
    /// Ctrl+P 快速打开：项目全库索引 + 过滤串
    palette: palette::Palette,
    /// 标签栏：每格对应一个标签，**当前活动那一格是 `None`**（它的状态在下面的活动字段里）。
    /// 用「活动态外置 + 其它格存整份 Doc」而不是 `Vec<Doc> + 索引`，是为了让所有既有
    /// 编辑代码继续直接读 `self.editor`，一行都不用改。
    tabs: Vec<Option<Doc>>,
    /// 当前活动标签在 `tabs` 里的下标
    active_tab: usize,
    /// 打开/上次保存时磁盘文件的 (路径, 修改时间)。保存前比对它来判断
    /// 「文件被外部改过」——不使用文件监听，因为改名的文件不会产生内容变化事件。
    disk_seen: Option<(std::path::PathBuf, u64)>,
    /// 冲突提示已经出现过一次：再按一次保存就照写。不做自动合并。
    confirm_overwrite: bool,
    /// 上一次写草稿时的 (revision, 时间)。用来节流：同一版本不重复写，
    /// 两版之间至少隔 3 秒，避免每帧序列化整篇文档。
    draft_last: Option<(u64, std::time::Instant)>,
    /// 字数缓存：(revision, 字数)。只在 revision 变化时重算——
    /// 100 万字文档每帧全量数一遍会把输入延迟拉起来。
    word_cache: (u64, usize),
    /// 顶部菜单当前展开的那一组；`None` = 全部收起
    open_menu: Option<menu::MenuId>,
    /// 导出面板（Ctrl+Shift+B）是否打开
    export_panel_open: bool,
    /// 关于对话框是否打开
    about_open: bool,
    /// 项目导航栏是否展开（默认展开；有项目根时才显示）
    nav_open: bool,
    /// 当前文档所属项目根（最近的 `project.md` 所在目录）
    project_root: Option<std::path::PathBuf>,
    /// 项目书名（`project.md` title，没有就用目录名）
    project_title: String,
    /// 导航树缓存：打开/保存/切标签时刷新，渲染路径不扫盘
    nav_nodes: Vec<nav::NavEntry>,
    /// 项目总字数缓存 + 上次计算时间（最多每 3 秒重算一次）
    project_words: usize,
    project_words_at: Option<std::time::Instant>,
}

/// 文件的修改时间（毫秒）。读不到就是 `None`。
fn mtime_of(path: &std::path::Path) -> Option<u64> {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
}

impl Focusable for MarkDocs {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// 代码块头部显示的语言名：没写语言就叫「纯文本」（对齐 Typora 的说法）
fn fence_label(br: &BlockRef) -> String {
    br.fence_info
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "纯文本".to_string())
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
        self.project_words_at = None;
    }

    fn nav_visible(&self) -> bool {
        self.project_root.is_some() && self.nav_open && !self.pending_close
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
        // 改名浮层：退格删新名字里的一个字
        if self.rename_open {
            self.rename_buf.pop();
            cx.notify();
            return;
        }
        // 大纲过滤输入态：退格删过滤词（一个字符，不是一行）
        if self.outline_filter_on {
            self.outline_filter.pop();
            self.outline_scroll_rows = 0.0;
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
        self.editor.backspace();
        cx.notify();
    }

    /// 重算命中并跳到第一个
    fn refind(&mut self) {
        self.search_hits = if self.search_query.is_empty() {
            Vec::new()
        } else {
            self.editor.find_all(&self.search_query)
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
        self.refind();
        cx.notify();
    }

    /// Ctrl+H：打开替换面板（查找面板的超集，共用命中列表）
    fn replace(&mut self, _: &Replace, _: &mut Window, cx: &mut Context<Self>) {
        self.search_open = true;
        self.replace_open = true;
        self.replace_focus = 0;
        self.refind();
        cx.notify();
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
            self.editor.find_all(&self.search_query)
        };
    }

    /// Ctrl+Enter：全部替换（整篇一条撤销）
    fn replace_all(&mut self, _: &ReplaceAll, _: &mut Window, cx: &mut Context<Self>) {
        if !self.replace_open || self.search_query.is_empty() {
            return;
        }
        let n = self
            .editor
            .replace_all(&self.search_query, &self.replace_with.clone());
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

    fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        // 输入法组合中按 Esc：先只取消这一串拼音（不能顺手把查找面板也关了）
        if self.editor.composition.is_some() {
            self.editor.composition = None;
            cx.notify();
            return;
        }
        // 菜单下拉 / 导出面板 / 关于：Esc 先收最上层的浮层，别顺手把查找也关了
        if self.open_menu.is_some() || self.export_panel_open || self.about_open {
            self.open_menu = None;
            self.export_panel_open = false;
            self.about_open = false;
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
            self.rename_open = false;
            self.status = Some("已取消改名".to_string());
            cx.notify();
            return;
        }
        // 反链面板：Esc 只收面板
        if self.palette.backlinks_open {
            self.palette.backlinks_open = false;
            cx.notify();
            return;
        }
        // 快速打开面板：Esc 只收面板
        if self.palette.open {
            self.palette.close();
            cx.notify();
            return;
        }
        self.search_open = false;
        self.search_hits.clear();
        self.search_cur = 0;
        self.replace_open = false;
        self.replace_with.clear();
        self.replace_focus = 0;
        cx.notify();
    }

    fn indent(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        // 替换面板开着时，Tab 在「查找」「替换为」两个框之间切换
        if self.replace_open {
            self.replace_focus = 1 - self.replace_focus;
            cx.notify();
            return;
        }
        self.editor.indent();
        self.editor.reveal_caret();
        cx.notify();
    }

    fn outdent(&mut self, _: &Outdent, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.outdent();
        self.editor.reveal_caret();
        cx.notify();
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

    fn toggle_outline(&mut self, _: &ToggleOutline, _: &mut Window, cx: &mut Context<Self>) {
        self.outline = !self.outline;
        // 宽度变了没关系：下一帧 prepaint 会 set_max_width，按新宽度整体重排
        cx.notify();
    }

    /// 大纲过滤（`Ctrl+Shift+L`）：侧栏没开就先开，然后进入输入态
    fn outline_filter_start(&mut self, _: &OutlineFilter, _: &mut Window, cx: &mut Context<Self>) {
        self.outline = true;
        self.outline_filter_on = true;
        self.outline_scroll_rows = 0.0;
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
        self.palette.backlinks_open = true;
        let n = self.palette.backlinks.len();
        self.status = Some(match n {
            0 => "没有其他笔记引用本文".to_string(),
            _ => format!("反链 {n} 处 · ↑↓ 选 · Enter 打开 · Esc 关闭"),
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
    fn open_rename(&mut self, _: &RenameFile, _: &mut Window, cx: &mut Context<Self>) {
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
        self.status = Some("输入新文件名 · Enter 确认 · Esc 取消".to_string());
        cx.notify();
    }

    /// 执行改名：先落盘当前内容，再改文件名，最后批量改引用
    fn do_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let dark = !DARK_MODE.load(Ordering::Relaxed);
        DARK_MODE.store(dark, Ordering::Relaxed);
        self.status = Some(if dark { "深色主题" } else { "浅色主题" }.to_string());
        // 记住选择：下次启动不用再切一次
        ui_save();
        cx.notify();
    }

    /// 视图菜单 / 状态栏开关：展开或收起项目文件树（没有项目时只给提示）
    fn toggle_nav(&mut self, _: &ToggleNav, _: &mut Window, cx: &mut Context<Self>) {
        if self.project_root.is_none() {
            self.status = Some("当前文件不在项目里（目录及上级没有 project.md）".to_string());
            cx.notify();
            return;
        }
        self.nav_open = !self.nav_open;
        if self.nav_open {
            self.nav_nodes = self
                .project_root
                .as_ref()
                .map(|r| nav::scan(r))
                .unwrap_or_default();
        }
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
            self.open_menu = None;
        }
        cx.notify();
    }

    /// 顶部菜单项的统一分派：调用既有的动作方法，不复制编辑逻辑
    fn run_menu(&mut self, action: menu::MenuAction, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu = None;
        match action {
            menu::MenuAction::NewTab => self.new_tab(window, cx),
            menu::MenuAction::OpenFile | menu::MenuAction::Import => {
                self.open_file(&OpenFile, window, cx)
            }
            menu::MenuAction::OpenRecent => self.toggle_recent(&ToggleRecent, window, cx),
            menu::MenuAction::Save => self.save(&Save, window, cx),
            menu::MenuAction::SaveAs => self.save_as(&SaveAs, window, cx),
            menu::MenuAction::RenameFile => self.open_rename(&RenameFile, window, cx),
            menu::MenuAction::CloseTab => self.close_tab(window, cx),
            menu::MenuAction::Exit => {
                if self.should_close(window, cx) {
                    window.remove_window();
                }
            }
            menu::MenuAction::Undo => self.undo(&Undo, window, cx),
            menu::MenuAction::Redo => self.redo(&Redo, window, cx),
            menu::MenuAction::Find => self.find(&Find, window, cx),
            menu::MenuAction::Replace => self.replace(&Replace, window, cx),
            menu::MenuAction::SelectAll => self.select_all(&SelectAll, window, cx),
            menu::MenuAction::Bold => self.toggle_bold(&ToggleBold, window, cx),
            menu::MenuAction::ToggleNav => self.toggle_nav(&ToggleNav, window, cx),
            menu::MenuAction::ToggleBacklinks => {
                self.toggle_backlinks(&ToggleBacklinks, window, cx)
            }
            menu::MenuAction::ToggleOutline => self.toggle_outline(&ToggleOutline, window, cx),
            menu::MenuAction::ToggleTheme => self.toggle_theme(&ToggleTheme, window, cx),
            menu::MenuAction::ZoomIn => self.zoom_in(&ZoomIn, window, cx),
            menu::MenuAction::ZoomOut => self.zoom_out(&ZoomOut, window, cx),
            menu::MenuAction::ZoomReset => self.zoom_reset(&ZoomReset, window, cx),
            menu::MenuAction::About => self.about_open = true,
            menu::MenuAction::ExportPanel => {
                self.export_panel_open = true;
            }
            menu::MenuAction::ExportHtml => self.export_target(ExportJob::Html, window, cx),
            menu::MenuAction::ExportDocx => self.export_target(ExportJob::Docx, window, cx),
            menu::MenuAction::ExportPdf => self.export_target(ExportJob::Pdf, window, cx),
            menu::MenuAction::ExportEpub => self.export_target(ExportJob::Epub, window, cx),
            menu::MenuAction::ExportSite => self.export_target(ExportJob::Site, window, cx),
            menu::MenuAction::PublishSite => self.export_target(ExportJob::Publish, window, cx),
        }
        cx.notify();
    }

    /// 成书导出入口：组装当前项目（无项目时为当前文档）→ 让用户选项位置 → 写盘。
    ///
    /// 组装与打包都在 core 纯函数里完成；这里只负责选路径和把结果写进状态栏。
    /// 导出产物绝不写回源 `.md`。
    fn export_target(&mut self, job: ExportJob, window: &mut Window, cx: &mut Context<Self>) {
        let (book, mut notes) = match book_export::build_book(
            self.project_root.as_deref(),
            &self.editor.doc,
            self.path.as_deref(),
            &self.export_title(),
        ) {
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
        let dir = self
            .project_root
            .clone()
            .or_else(|| self.base_dir.clone())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let suggested = job.suggested(&book);
        self.status = Some("选择导出位置…".to_string());
        cx.notify();

        if job.is_dir() {
            let prompt = if job == ExportJob::Publish {
                "选择站点输出文件夹（生成后可直接部署）"
            } else {
                "选择静态网站输出文件夹"
            };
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
                let result = bundle
                    .files
                    .first()
                    .ok_or_else(|| "导出没有生成任何文件".to_string())
                    .and_then(|(_, data)| {
                        std::fs::write(&path, data).map_err(|e| format!("写入失败：{e}"))
                    });
                this.update_in(cx, |v, _, cx| {
                    v.status = Some(match result {
                        Ok(_) => {
                            let mut s = format!("{} → {}", job.ok_verb(), path.display());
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

    /// 侧栏点击命中：按固定行高算第几行。行高固定，但要减去列表已经滚过的行
    fn outline_hit(&self, x: Pixels, y: Pixels) -> Option<usize> {
        let bounds = self.last_bounds?;
        if !self.outline || x >= px(OUTLINE_W) {
            return None;
        }
        let rows = self.outline_rows();
        let rel = (y - bounds.top()).as_f32() + self.outline_scroll_rows * OUTLINE_ROW_H;
        let row = outline_row_index(rel, rows.len())?;
        rows.get(row).map(|(idx, _, _)| *idx)
    }

    fn delete_forward(&mut self, _: &DeleteForward, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_right(false);
        self.editor.backspace();
        cx.notify();
    }

    fn newline(&mut self, _: &InsertNewline, window: &mut Window, cx: &mut Context<Self>) {
        // 改名浮层：回车 = 执行改名
        if self.rename_open {
            self.do_rename(window, cx);
            return;
        }
        // 反链面板开着时，回车 = 打开选中的引用方
        if self.palette.backlinks_open {
            self.open_backlink(window, cx);
            return;
        }
        // 快速打开面板开着时，回车 = 打开选中项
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
        // 替换面板：焦点在「替换为」时回车 = 替换这一处并跳到下一个
        if self.replace_open && self.replace_focus == 1 {
            self.replace_current();
            cx.notify();
            return;
        }
        // 查找面板开着时，回车 = 下一个命中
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
        self.save_to(path);
        cx.notify();
    }

    /// 序列化并写盘。成功时把 `saved_rev` 追上当前版本，脏标记自己就消失了。
    ///
    /// 写之前先比一次 mtime：文件被外部编辑器/网盘改过就只提示、不写，
    /// 第二次按保存才覆盖。二选一是刻意的——自动合并会两边都毁。
    fn save_to(&mut self, path: std::path::PathBuf) -> bool {
        if self.path.as_deref() == Some(path.as_path()) {
            if let (Some((seen_path, seen_at)), Some(now)) =
                (self.disk_seen.as_ref(), mtime_of(&path))
            {
                if seen_path == &path && *seen_at != now && !self.confirm_overwrite {
                    self.confirm_overwrite = true;
                    self.status =
                        Some("文件已被外部修改 · 再按一次 Ctrl+S 覆盖，Esc 取消".to_string());
                    return false;
                }
            }
        }
        let md = self.editor.markdown();
        let ok = match std::fs::write(&path, md) {
            Ok(_) => {
                self.saved_rev = self.editor.revision;
                // 换了目录，相对路径图片的解析基准也要跟着换
                self.base_dir = path.parent().map(|d| d.to_path_buf());
                self.images.clear();
                self.image_pending.clear();
                self.confirm_overwrite = false;
                self.disk_seen = mtime_of(&path).map(|m| (path.clone(), m));
                // 已经落盘，草稿没有必要再留
                drafts::clear(&path);
                self.draft_last = None;
                self.status = Some(format!("已保存 → {}", path.display()));
                recent_touch(&mut self.recent, &path);
                self.path = Some(path);
                self.sync_project();
                true
            }
            Err(e) => {
                let hint = match e.kind() {
                    std::io::ErrorKind::PermissionDenied => "（只读或没有权限）",
                    _ => "",
                };
                self.status = Some(format!("保存失败{hint}：{e} · Ctrl+S 重试"));
                false
            }
        };
        ok
    }

    /// 脏内容写一份崩溃草稿。节流规则：同一 revision 不写、两版之间至少 3 秒。
    ///
    /// 放在每帧的入口调用：只在真的改过之后才会走到序列化，正常浏览零开销。
    fn maybe_write_draft(&mut self) {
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
        let md = self.editor.markdown();
        drafts::put(&path, &md);
        self.draft_last = Some((rev, std::time::Instant::now()));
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
                this.update_in(cx, |v, _, cx| {
                    v.save_to(path);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Ctrl+O：换成另一个文件。脏文档先走一遍确认，避免手滑丢改动。
    fn open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_dirty() {
            self.status = Some("有未保存改动：先 Ctrl+S 或关窗时选择放弃再打开".to_string());
            cx.notify();
            return;
        }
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
            this.update_in(cx, |v, window, cx| v.open_path(&picked, window, cx))
                .ok();
        })
        .detach();
    }

    /// 真正把某个路径读进编辑器。打开文件、最近列表、拖拽三条入口共用这一段。
    fn open_path(&mut self, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_dirty() {
            self.status = Some("有未保存改动：先 Ctrl+S 或关窗时选择放弃再打开".to_string());
            self.show_recent = false;
            cx.notify();
            return;
        }
        use markdocs_core::import::SourceKind;
        let kind = SourceKind::of_path(path);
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
        let new_doc = Doc {
            editor,
            path: Some(picked.clone()),
            saved_rev: 0,
            base_dir,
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
            self.images.clear();
            self.image_pending.clear();
        }
        // 导入来的文档在硬盘上还不存在，要先当成「有未保存改动」，
        // 否则标签不显示 ● 、关窗也不提醒，用户会以为已经落盘了
        self.saved_rev = if kind == SourceKind::Markdown {
            self.editor.revision
        } else {
            0
        };
        // 记下打开时的磁盘时间：之后保存前用它判断文件有没有被别人改过
        self.disk_seen = mtime_of(&picked).map(|m| (picked.clone(), m));
        self.confirm_overwrite = false;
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
        // 项目根 / 导航树 / 图片兜底根全部跟着当前文档走
        self.sync_project();
        self.search_open = false;
        self.search_hits.clear();
        self.search_query.clear();
        // 换文档/换标签时替换面板一起收掉，别让「替换为」串到新文档上
        self.replace_open = false;
        self.replace_with.clear();
        self.replace_focus = 0;
        self.last_caret = None;
        // 最近列表记录**来源文件**：点它等于再做一次导入，比记住还没生成的 .md 更有意义
        recent_touch(&mut self.recent, path);
        self.save_session();
        cx.notify();
    }

    /// 由平台在关窗时回调：返回 false 表示先别关。
    fn should_close(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.force_close || !self.any_dirty() {
            return true;
        }
        self.pending_close = true;
        cx.notify();
        false
    }

    /// 确认层「保存并关闭」：先落盘，写成功才真的关。
    fn confirm_save_and_close(
        &mut self,
        _: &gpui::ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 还没路径就没法直接关，转去另存为；存完再关一次就行
        let Some(path) = self.path.clone() else {
            // 别的标签还是脏的就别急着另存为，先把它们写掉
            if self.save_background_tabs() {
                self.pending_close = false;
                self.save_as(&SaveAs, window, cx);
                return;
            }
            self.pending_close = false;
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
            match std::fs::write(&path, d.editor.markdown()) {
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
    fn confirm_discard(
        &mut self,
        _: &gpui::ClickEvent,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.pending_close = false;
        self.force_close = true;
        window.remove_window();
    }

    /// 确认层「取消」：回到编辑。
    fn confirm_cancel(&mut self, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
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
        Doc {
            editor: std::mem::replace(&mut self.editor, incoming.editor),
            path: std::mem::replace(&mut self.path, incoming.path),
            saved_rev: std::mem::replace(&mut self.saved_rev, incoming.saved_rev),
            base_dir: std::mem::replace(&mut self.base_dir, incoming.base_dir),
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
        // 换文档/换标签时替换面板一起收掉，别让「替换为」串到新文档上
        self.replace_open = false;
        self.replace_with.clear();
        self.replace_focus = 0;
        self.last_caret = None;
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
        let Editor { layout, doc, .. } = &mut self.editor;
        layout.set_font_size(size, &doc.blocks);
        for d in self.tabs.iter_mut().flatten() {
            let Editor { layout, doc, .. } = &mut d.editor;
            layout.set_font_size(size, &doc.blocks);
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
        };
        let current = self.swap_active(fresh);
        self.tabs[self.active_tab] = Some(current);
        self.tabs.push(None);
        self.active_tab = self.tabs.len() - 1;
        self.search_open = false;
        self.search_hits.clear();
        self.search_query.clear();
        // 换文档/换标签时替换面板一起收掉，别让「替换为」串到新文档上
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
        // 换文档/换标签时替换面板一起收掉，别让「替换为」串到新文档上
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

    /// 图片走「读到就缓存」的策略：原型阶段同步解码足够，
    /// 真要处理大图/网络图得挪到后台线程，接口不用变。
    fn image_for(&mut self, url: &str) -> Option<Arc<RenderImage>> {
        if let Some(hit) = self.images.get(url) {
            return hit.clone();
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

    fn on_mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // 确认层在前时，正文不接受点击（否则点确认按钮会顺带把光标挪走）
        if self.pending_close {
            return;
        }
        // 浮层（导出面板 / 关于 / 快速打开 / 最近 / 语言菜单）盖着时正文不接点击
        if self.export_panel_open
            || self.about_open
            || self.palette.open
            || self.show_recent
            || self.lang_menu.is_some()
        {
            return;
        }
        // 菜单展开时点正文任意处：只收起菜单，不挪光标
        if self.open_menu.is_some() {
            self.open_menu = None;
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
        }
        // 大纲侧栏：点标题跳到那一块（把块顶滚到视口顶端）
        if let Some(idx) = self.outline_hit(e.position.x, e.position.y) {
            self.editor.set_caret(idx, 0);
            // 大文档还在补排时，上面未排的块高度是 0，y_of 会把目标算到很前面
            self.editor.ensure_laid_out(idx);
            let top = self.editor.layout.y_of(idx);
            self.editor.scroll = top;
            cx.notify();
            return;
        }
        // 任务列表勾选框：点方框只切状态，不挪光标
        if let Some(idx) = task_box_at(&self.task_boxes, e.position) {
            self.editor.toggle_task(idx);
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
        self.selecting = true;
        if let Some((block, byte)) = self.hit_test(e.position.x, e.position.y) {
            self.editor.set_caret(block, byte);
            cx.notify();
        }
    }

    /// 折叠/展开一块代码块。光标在块里时不让折（字会打进看不见的地方），
    /// 和 `Editor::set_caret` 的自动展开是同一个理由。
    fn toggle_fold_at(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.editor.caret.block == idx && !self.editor.is_folded(idx) {
            self.status = Some("光标在这个块里，先移开再折叠".to_string());
            cx.notify();
            return;
        }
        match self.editor.toggle_fold(idx) {
            Some(on) => {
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

    /// Ctrl+点击 `[[名字]]`：按项目索引找同名文件并切过去；找不到/重名就用状态栏说清楚。
    fn open_wiki(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        match self.palette.wiki_target(&name) {
            Ok(path) => {
                self.open_path(&path, window, cx);
                self.status = Some(format!("双链 → {}", path.display()));
            }
            Err(msg) => {
                self.status = Some(format!("[[{name}]] {msg}"));
                cx.notify();
            }
        }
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
        if !self.selecting {
            return;
        }
        if let Some((block, byte)) = self.hit_test(e.position.x, e.position.y) {
            if self.editor.caret.block == block {
                self.editor.caret.byte = byte;
                cx.notify();
            }
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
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
                Arc::new(markdocs_core::layout::layout_block(
                    block,
                    self.editor.layout.metrics(),
                    &[],
                ))
            });
        let rel_y = doc_y.as_f32() - block_top;
        // 表格是二维的：先按 y 定行，再按 x 定列，最后单元格内按字宽定字节
        if let Some(t) = &layout.table {
            let row = t.row_of_y(rel_y);
            let y_in_row = rel_y - t.row_top(row);
            let inner = (x - bounds.left() - plan_content_left(bounds, self.outline)).as_f32();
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
        let target = (x - bounds.left() - plan_content_left(bounds, self.outline)).as_f32();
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

/// 把文档里的图片 URL 解析成本机路径。网络图暂不支持（返回 None）。
/// 视图层准备一帧所需的数据：可见块 + 每行的字节区间。
struct FramePlan {
    blocks: Vec<BlockRef>,
    caret: Option<CaretBox>,
    selection: Vec<SelBox>,
    /// 查找命中：(块, 字节区间, 是否当前命中)
    hits: Vec<(usize, Range<usize>, bool)>,
    /// 有待绘制的图片：(版心内左偏移, 块顶 y, 显示宽, 显示高, URL)
    images: Vec<(f32, f32, f32, f32, String)>,
    /// 行内公式：(版心内左偏移, 盒子顶 y, 盒子宽, 盒子高, LaTeX 源码)
    inline_maths: Vec<(f32, f32, f32, f32, String)>,
}

/// 一处可见文本行：字节区间 + 行顶相对块顶的偏移 + 行高 + 片段。
struct LineRef {
    range: Range<usize>,
    dy: f32,
    h: f32,
    /// 文本段 / 行内图片，各自带 x 偏移（相对版心左沿）
    pieces: Vec<Piece>,
}

impl LineRef {
    fn is_object(&self) -> bool {
        matches!(self.pieces.as_slice(), [Piece::Image { .. }])
    }
}

/// 查询串里的表格：网格 + 二维几何，绘制时按行列摆
#[derive(Clone)]
struct TableRef {
    grid: markdocs_core::model::Table,
    geo: markdocs_core::layout::TableLayout,
}

struct BlockRef {
    idx: usize,
    top: f32,
    kind: BlockKind,
    /// 嵌套层数：列表符号、勾选框要跟着正文一起右移（排版在 core 里做）
    indent: u8,
    text: String,
    runs: Vec<markdocs_core::model::Run>,
    /// 行内链接（源字节区间 + 目标）
    links: Vec<markdocs_core::model::InlineLink>,
    /// 脚注引用（源字节区间 + 标签）
    footnotes: Vec<(usize, usize, String)>,
    lines: Vec<LineRef>,
    /// 光标块要显示的语法标记（源字节位置 → 标记文本），其他块为空
    ghost: Vec<(usize, String)>,
    /// 输入法还在组合中的串（源字节位置 → 拼音/候选字）。
    /// 它不在文档里，但要占宽度、要画出来，否则拼音会压在后面的文字上。
    ime: Option<(usize, String)>,
    lh: f32,
    /// 块顶到首行的头部高度（代码块的语言条，其他块为 0）
    header: f32,
    /// 这块是不是折叠着的代码块（折叠时 `lines` 为空，只画头部）
    folded: bool,
    /// 代码块围栏的语言原文（` ```rust ` → `rust`），写回和标签都用它
    fence_info: Option<String>,
    /// 行间公式的排版盒子（不在编辑态时有值，此时 `lines` 为空）
    math: Option<markdocs_core::math::MBox>,
    /// Mermaid 图（```mermaid 代码块，不在编辑态时有值）
    diagram: Option<markdocs_core::mermaid::DBox>,
    /// 表格块的网格与几何（其他块为 None）
    table: Option<TableRef>,
}

struct CaretBox {
    block: usize,
    byte: usize,
}

struct SelBox {
    block: usize,
    range: Range<usize>,
}

struct DocElement {
    view: Entity<MarkDocs>,
}

struct PrepaintState {
    /// (行顶 y, 版心内 x 偏移, 已 shape 的一段, 块类型)
    lines: Vec<(f32, f32, ShapedLine, BlockKind)>,
    markers: Vec<(f32, ShapedLine, f32)>,
    bgs: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
    /// 查找命中高亮（黄色；当前命中橙色）
    hits: Vec<PaintQuad>,
    /// 任务列表的勾选框（窗口坐标）
    checks: Vec<PaintQuad>,
    /// Mermaid 图的折线/三角。`paint_path` 只能在 paint 阶段调用，
    /// 所以 prepaint 里先把 `Path` 构建好，paint 时按顺序刷出去
    paths: Vec<(gpui::Path, gpui::Background)>,
    /// 表格单元格：(行顶, 左沿, 已 shape 的文本, 行高)
    cells: Vec<(Pixels, Pixels, ShapedLine, f32)>,
    /// 勾选框内对勾的位置与字形
    check_marks: Vec<(Point<Pixels>, ShapedLine)>,
    /// 大纲侧栏：(行顶, 左沿, 已 shape 的标题, 字号)
    outline_rows: Vec<(Pixels, Pixels, ShapedLine, Pixels)>,
    /// 行内公式：(左沿, 盒子顶, 宽, 高, 源码)
    inline_maths: Vec<(Pixels, Pixels, f32, f32, String)>,
    caret_bounds: Option<Bounds<Pixels>>,
    /// (版心内左偏移, 块顶 y, 显示宽, 显示高, 位图；None 表示加载失败)
    images: Vec<(f32, f32, f32, f32, Option<Arc<RenderImage>>)>,
}

/// 列表符号 / 引用竖线：块首行左侧的装饰，不参与文本偏移
fn marker_text(kind: BlockKind, indent: u8) -> Option<String> {
    match kind {
        BlockKind::Bullet => Some("•".to_string()),
        BlockKind::Ordered(n) => Some(format!("{n}.")),
        // 引用层数就是竖线条数：`> > x` 画两道（中间加细空格，否则糊成一条粗线）
        BlockKind::Quote => Some(format!("{}▌", "▌  ".repeat(indent as usize))),
        // 任务列表的方框是画出来的（点击区域要能精确命中），不用文字代替
        _ => None,
    }
}

const CHECK_SIZE: f32 = 13.0;

/// 勾选框点中了哪一块：`task_boxes` 是每帧 prepaint 记下的窗口坐标矩形。
fn task_box_at(boxes: &[(usize, Bounds<Pixels>)], p: Point<Pixels>) -> Option<usize> {
    boxes
        .iter()
        .find(|(_, rect)| rect.contains(&p))
        .map(|(idx, _)| *idx)
}

impl Element for DocElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = GpuiStyle::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _rl: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let view = self.view.clone();
        let outline_open = view.read(cx).outline;
        let plan = view.update(cx, |v, _| {
            v.last_bounds = Some(bounds);
            v.editor.viewport_height = bounds.size.height.as_f32() as f64;
            // 窗口变窄/变宽时按实际可用宽度重排，避免文字溢出窗口
            let avail = ((bounds.size.width.as_f32() - if v.outline { OUTLINE_W } else { 0.0 })
                - 2.0 * MARGIN)
                .clamp(280.0, CONTENT_WIDTH);
            v.editor.layout.set_max_width(avail, &v.editor.doc.blocks);
            let visible = v.editor.visible();
            let active = v.editor.caret.block;
            let mut refs = Vec::new();
            let mut images: Vec<(f32, f32, f32, f32, String)> = Vec::new();
            let mut inline_maths: Vec<(f32, f32, f32, f32, String)> = Vec::new();
            for (idx, y) in visible {
                let block = v.editor.doc.blocks[idx].clone();
                let lh = fs() * LINE_RATIO * Metrics::scale_for(block.kind);
                // 光标所在块要把 `**` `## ` 之类标记算进排版，才能和屏幕完全对上
                let mut ghost = if idx == active {
                    v.editor.caret_ghost()
                } else {
                    Vec::new()
                };
                // 脚注定义行：永久显示一个灰色上标标签，读起来就是「¹  说明」
                if block.kind == BlockKind::FootnoteDef {
                    if let Some(sup) = block.footnotes.first().and_then(|(_, _, label)| {
                        markdocs_core::inline::footnote_superscript(label)
                    }) {
                        if !ghost.iter().any(|(p, _)| *p == 0) {
                            ghost.push((0usize, format!("{sup}  ")));
                            ghost.sort_by_key(|(p, _)| *p);
                        }
                    }
                }
                // 组合中的拼音也算进排版宽度：不这么做，拼音会直接压在后面的文字上。
                // 它只加宽度（layout_ghost），显示串里另有一段带下划线的真字符。
                let ime = if idx == active {
                    v.editor
                        .composition
                        .as_ref()
                        .filter(|s| !s.is_empty())
                        .map(|s| (v.editor.caret.byte, s.clone()))
                } else {
                    None
                };
                let layout_ghost = if let Some((at, s)) = &ime {
                    let mut g = ghost.clone();
                    g.push((*at, s.clone()));
                    g.sort_by_key(|(p, _)| *p);
                    g
                } else {
                    ghost.clone()
                };
                let layout = if idx == active {
                    // 光标在公式块里：按源码排版（`render_math = false`），
                    // 否则画出来的是公式、没有字可动
                    Arc::new(markdocs_core::layout::layout_block_ex(
                        &block,
                        v.editor.layout.metrics(),
                        &layout_ghost,
                        false,
                    ))
                } else {
                    v.editor.layout.cache_peek(idx).cloned().unwrap_or_else(|| {
                        Arc::new(markdocs_core::layout::layout_block(
                            &block,
                            v.editor.layout.metrics(),
                            &[],
                        ))
                    })
                };
                let mut dy = layout.header;
                let lines: Vec<LineRef> = layout
                    .lines
                    .iter()
                    .map(|l| {
                        let r = LineRef {
                            range: l.start..l.end,
                            dy,
                            h: l.h,
                            pieces: l.pieces.clone(),
                        };
                        dy += l.h;
                        r
                    })
                    .collect();
                // 图片块没有文本行，整块就是一个对象：宽度取排版算出的显示宽
                if block.kind == BlockKind::Image {
                    let w = layout.width;
                    let h = (layout.height - v.editor.layout.metrics().block_gap).max(1.0);
                    images.push((
                        0.0,
                        y as f32 - v.editor.scroll as f32,
                        w,
                        h,
                        block.text.clone(),
                    ));
                }
                // 行内图片 / 行内公式：逐个片段摆位置。独占一行的对象要补上下留白，
                // 和文字同行的对象贴着行底（baseline 对齐）
                let block_top = y as f32 - v.editor.scroll as f32;
                for lr in &lines {
                    let obj_line = lr.is_object();
                    for p in &lr.pieces {
                        if let Piece::Image { pos, x, w, h } = *p {
                            if let Some(im) = block.images.iter().find(|im| im.pos == pos) {
                                let top = if obj_line {
                                    block_top + lr.dy + markdocs_core::layout::OBJ_VGAP * 0.5
                                } else {
                                    block_top + lr.dy + (lr.h - h).max(0.0)
                                };
                                images.push((x, top, w, h, im.url.clone()));
                            } else if let Some((_, src)) =
                                block.inline_math.iter().find(|(p2, _)| *p2 == pos)
                            {
                                // 行内公式：垂直居中在这条行里，绘制时按源码现算字形
                                let top = if obj_line {
                                    block_top + lr.dy + markdocs_core::layout::OBJ_VGAP * 0.5
                                } else {
                                    block_top + lr.dy + (lr.h - h).max(0.0)
                                };
                                inline_maths.push((x, top, w, h, src.clone()));
                            }
                        }
                    }
                }
                refs.push(BlockRef {
                    idx,
                    top: block_top,
                    kind: block.kind,
                    indent: block.indent,
                    text: block.text,
                    runs: block.runs,
                    links: block.links,
                    footnotes: block.footnotes.clone(),
                    lines,
                    ghost,
                    ime,
                    lh,
                    header: layout.header,
                    folded: matches!(block.kind, BlockKind::CodeFence(_))
                        && layout.lines.is_empty(),
                    fence_info: block.fence_info.clone(),
                    math: layout.math.clone(),
                    diagram: layout.diagram.clone(),
                    table: match (block.table.clone(), layout.table.clone()) {
                        (Some(grid), Some(geo)) => Some(TableRef { grid, geo }),
                        _ => None,
                    },
                });
            }
            let caret = CaretBox {
                block: v.editor.caret.block,
                byte: v.editor.caret.byte,
            };
            let selection = match v.editor.selection_range() {
                Some((a, b)) if a.block == b.block => vec![SelBox {
                    block: a.block,
                    range: a.byte..b.byte,
                }],
                _ => Vec::new(),
            };
            let cur = v.search_cur;
            let hits = v
                .search_hits
                .iter()
                .enumerate()
                .map(|(i, (block, start, end))| (*block, *start..*end, i == cur && v.search_open))
                .collect();
            FramePlan {
                blocks: refs,
                caret: Some(caret),
                selection,
                hits,
                images,
                inline_maths,
            }
        });

        let content_x = bounds.left() + plan_content_left(bounds, outline_open);
        // 文里出现 `[[双链]]` 而项目索引还没建：就地建一次。双链要判断「指得到吗」
        // 才能决定紫/红，不建就只能一律按普通双链画（断链看不出来）。
        {
            let has_wiki = plan.blocks.iter().any(|b| {
                b.links
                    .iter()
                    .any(|l| matches!(l.kind, markdocs_core::model::LinkKind::Wiki))
            });
            if has_wiki && !view.read(cx).palette.ready() {
                if let Some(p) = view.read(cx).path.clone() {
                    view.update(cx, |v, _| v.palette.sync_doc(&p));
                }
            }
        }
        // 图片解码在 prepaint 里做：这里能改 view，缓存也挂在 view 上。
        // 每帧只解 IMAGE_DECODE_PER_FRAME 张，剩下的排到后续帧：
        // 一屏十几张大图时先保证版面出来，再逐帧把图补上。
        view.update(cx, |v, _| v.image_budget = IMAGE_DECODE_PER_FRAME);
        let mut images: Vec<(f32, f32, f32, f32, Option<Arc<RenderImage>>)> = Vec::new();
        for (dx, top, w, h, url) in plan.images {
            let data = view.update(cx, |v, _| v.image_for(&url));
            images.push((dx, top, w, h, data));
        }
        // 还有没解完的：清掉待办清单并请求重绘，下一帧继续解一张
        view.update(cx, |v, cx| {
            if !v.image_pending.is_empty() {
                v.image_pending.clear();
                cx.notify();
            }
        });
        let mut lines = Vec::new();
        let mut markers: Vec<(f32, ShapedLine, f32)> = Vec::new();
        let mut bgs: Vec<PaintQuad> = Vec::new();
        let mut caret_quad = None;
        let mut caret_bounds = None;
        let mut selection_quads = Vec::new();
        let mut hit_quads: Vec<PaintQuad> = Vec::new();
        let mut check_quads: Vec<PaintQuad> = Vec::new();
        let mut check_marks: Vec<(Point<Pixels>, ShapedLine)> = Vec::new();
        let mut task_boxes: Vec<(usize, Bounds<Pixels>)> = Vec::new();
        // 代码块头部：整条 = 折叠/展开，左侧语言标签 = 换语言
        let mut fold_boxes: Vec<(usize, Bounds<Pixels>)> = Vec::new();
        let mut lang_boxes: Vec<(usize, Bounds<Pixels>)> = Vec::new();
        let mut cells: Vec<(Pixels, Pixels, ShapedLine, f32)> = Vec::new();
        // Mermaid 图的折线：`paint_path` 只能在 paint 阶段调，这里先把 Path 建好
        let mut paths: Vec<(gpui::Path, gpui::Background)> = Vec::new();

        let base_font = font("Microsoft YaHei");
        let code_font = font("Consolas");
        // 大纲侧栏：底色 + 右侧分隔线 + 每行标题。行位置按固定行高算，
        // 点击命中（`outline_hit`）用的是同一套常量，两边不会漂。
        let mut outline_rows: Vec<(Pixels, Pixels, ShapedLine, Pixels)> = Vec::new();
        if outline_open {
            bgs.push(fill(
                Bounds::new(bounds.origin, size(px(OUTLINE_W), bounds.size.height)),
                rgb(th().outline_bg),
            ));
            bgs.push(fill(
                Bounds::new(
                    point(bounds.left() + px(OUTLINE_W) - px(1.0), bounds.top()),
                    size(px(1.0), bounds.size.height),
                ),
                rgb(th().status_sep),
            ));
            let headings = view.update(cx, |v, _| v.outline_rows());
            // 视野顶部所在的块：大纲据此选「当前小节」，正文一滚高亮就跟着走
            let top_block = view.update(cx, |v, _| v.editor.layout.block_at(v.editor.scroll));
            let active_row = outline_active(&headings, top_block);
            let active_block = active_row
                .map(|r| headings[r].0)
                .unwrap_or_else(|| plan.caret.as_ref().map(|c| c.block).unwrap_or(usize::MAX));
            // 行数放不进侧栏时让列表自己滚：高亮行必须留在视口里
            let visible = ((bounds.size.height.as_f32() - OUTLINE_TOP) / OUTLINE_ROW_H)
                .floor()
                .max(1.0);
            let filter_active = view.update(cx, |v, _| {
                !v.outline_filter.is_empty() || v.outline_filter_on
            });
            let target_scroll = view.update(cx, |v, _| {
                outline_follow(active_row, headings.len(), visible, v.outline_scroll_rows)
            });
            if (target_scroll - view.update(cx, |v, _| v.outline_scroll_rows)).abs() > 0.01 {
                view.update(cx, |v, cx| {
                    v.outline_scroll_rows = target_scroll;
                    cx.notify();
                });
            }
            let scroll_rows = target_scroll;
            if filter_active {
                // 侧栏顶部一条过滤提示（`Ctrl+Shift+L` 进入输入态，Esc 退出）
                let label = view.update(cx, |v, _| {
                    let word = if v.outline_filter.is_empty() {
                        "输入关键词…".to_string()
                    } else {
                        v.outline_filter.clone()
                    };
                    let mark = if v.outline_filter_on { "▌" } else { "" };
                    format!("过滤 {word}{mark}")
                });
                bgs.push(fill(
                    Bounds::new(
                        point(bounds.left(), bounds.top()),
                        size(px(OUTLINE_W) - px(1.0), px(OUTLINE_TOP - 6.0)),
                    ),
                    rgb(th().status_sep),
                ));
                let px_size = px(fs() - 4.0);
                let run = TextRun {
                    len: label.len(),
                    font: base_font.clone(),
                    color: rgb(th().text).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(label),
                    px_size,
                    &[run],
                    None,
                );
                outline_rows.push((
                    bounds.top() + px(6.0),
                    bounds.left() + px(12.0),
                    shaped,
                    px_size,
                ));
            }
            for (row, (idx, level, text)) in headings.iter().enumerate() {
                let top =
                    bounds.top() + px(OUTLINE_TOP + (row as f32 - scroll_rows) * OUTLINE_ROW_H);
                // 完全落在侧栏可视区外的行不用画（自绘不走 overflow 裁剪）
                if top < bounds.top() + px(OUTLINE_TOP - OUTLINE_ROW_H) || top > bounds.bottom() {
                    continue;
                }
                // 字号按级别递减，缩进按级别递增：三级以内够用，更深的按三级算
                let depth = (*level).clamp(1, 3) as f32;
                let px_size = px(fs() - 2.0 - (depth - 1.0) * 1.5);
                let color = if *idx == active_block {
                    rgb(th().accent)
                } else {
                    rgb(th().outline_text)
                };
                let run = TextRun {
                    len: text.len(),
                    font: base_font.clone(),
                    color: color.into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(text.clone()),
                    px_size,
                    &[run],
                    None,
                );
                let indent = 14.0 + (depth - 1.0) * 12.0;
                outline_rows.push((top, bounds.left() + px(indent), shaped, px_size));
            }
        }
        let layout_metrics = view.update(cx, |v, _| v.editor.layout.metrics().clone());
        let col_right = bounds.right() - plan_content_left(bounds, outline_open);
        for br in &plan.blocks {
            let scale = Metrics::scale_for(br.kind);
            let font_px = px(fs() * scale);
            let is_code = matches!(br.kind, BlockKind::CodeFence(_));
            let body_font = if is_code { &code_font } else { &base_font };

            // 代码块：整块底色 + 顶部头部条（语言标签 / 折叠按钮）。
            // 折叠的块 `lines` 为空，只剩头部这一条。
            // 画成 Mermaid 图的块跳过这一整套——它已经不是代码了，
            // 再压一层「mermaid · N 行」只会让人以为渲染失败
            if is_code && br.diagram.is_none() {
                let body_h: f32 = br.lines.iter().map(|l| l.h).sum();
                let box_w = col_right - content_x + px(20.0);
                let left = content_x - px(12.0);
                let top = bounds.top() + px(br.top);
                bgs.push(fill(
                    Bounds::new(point(left, top), size(box_w, px(br.header + body_h))),
                    rgb(th().code_bg),
                ));
                if br.header > 0.0 {
                    bgs.push(fill(
                        Bounds::new(point(left, top), size(box_w, px(br.header))),
                        rgb(th().code_header),
                    ));
                    // 头部和代码之间的分隔线：折叠时也留着，看着才是一条「标签条」
                    bgs.push(fill(
                        Bounds::new(
                            point(left, top + px(br.header) - px(1.0)),
                            size(box_w, px(1.0)),
                        ),
                        rgb(th().status_sep),
                    ));
                }
                // 语言标签（左）：点它换语言。没写语言就显示「纯文本」
                let lang_text = fence_label(br);
                let label_text = if br.folded {
                    let n = br.text.lines().count();
                    format!("{lang_text} · {n} 行")
                } else {
                    lang_text
                };
                let label_px = px((fs() * 0.78).max(11.0));
                let label_len = label_text.len();
                let label = window.text_system().shape_line(
                    SharedString::from(label_text),
                    label_px,
                    &[TextRun {
                        len: label_len,
                        font: code_font.clone(),
                        color: rgb(th().muted).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                );
                let label_h = label_px.as_f32() * 1.3;
                let label_y = br.top + (br.header - label_h) * 0.5;
                cells.push((
                    bounds.top() + px(label_y),
                    content_x,
                    label.clone(),
                    label_h,
                ));
                // 折叠角标（右）：▸ 折着 / ▾ 展开着
                let chev = if br.folded { "▸" } else { "▾" };
                let chev_shaped = window.text_system().shape_line(
                    SharedString::from(chev),
                    label_px,
                    &[TextRun {
                        len: chev.len(),
                        font: base_font.clone(),
                        color: rgb(th().muted).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                );
                let chev_x = col_right - px(18.0) - chev_shaped.width();
                cells.push((bounds.top() + px(label_y), chev_x, chev_shaped, label_h));
                // 命中区：整条头部 = 折叠/展开，左侧标签那一小片 = 换语言
                // （`lang_at` 先查，所以点标签不会顺带折叠）
                let head_rect = Bounds::new(point(left, top), size(box_w, px(br.header.max(1.0))));
                fold_boxes.push((br.idx, head_rect));
                lang_boxes.push((
                    br.idx,
                    Bounds::new(
                        point(content_x - px(4.0), top),
                        size(label.width() + px(10.0), px(br.header.max(1.0))),
                    ),
                ));
            }

            // 表格：二维网格自己画（表头底色 + 网格线 + 每格文本），不参与文本行。
            // 单元格里可能有多行（折行）+ 多个样式段（`**粗**`、`` `码` ``），
            // 所以逐行 shape，一行一条 ShapedLine、多个 TextRun。
            if let Some(t) = &br.table {
                let table_w = t.geo.width;
                let table_h: f32 = t.geo.row_hs.iter().sum();
                // 表头底色
                bgs.push(fill(
                    Bounds::new(
                        point(content_x, bounds.top() + px(br.top)),
                        size(
                            px(table_w),
                            px(t.geo.row_hs.first().copied().unwrap_or(t.geo.row_h)),
                        ),
                    ),
                    rgb(th().table_header_bg),
                ));
                // 横线：每行顶部一条，最后补一条底线
                for r in 0..=t.geo.rows {
                    let y_off = if r == t.geo.rows {
                        table_h
                    } else {
                        t.geo.row_top(r)
                    };
                    let y = bounds.top() + px(br.top + y_off);
                    let color = if r == 0 || r == t.geo.rows {
                        rgb(th().table_line)
                    } else {
                        rgb(th().table_line_soft)
                    };
                    bgs.push(fill(
                        Bounds::new(point(content_x, y), size(px(table_w), px(1.0))),
                        color,
                    ));
                }
                // 竖线：列与列之间
                for (_c, x) in t.geo.col_x.iter().enumerate().skip(1) {
                    bgs.push(fill(
                        Bounds::new(
                            point(content_x + px(*x), bounds.top() + px(br.top)),
                            size(px(1.0), px(table_h)),
                        ),
                        rgb(th().table_line_soft),
                    ));
                }
                for r in 0..t.geo.rows {
                    for c in 0..t.geo.col_x.len() {
                        let Some(cell) = t.geo.cell(r, c) else {
                            continue;
                        };
                        let align = t.grid.align_of(c);
                        for (li, line) in cell.lines.iter().enumerate() {
                            if line.spans.is_empty() {
                                continue;
                            }
                            let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
                            if text.is_empty() {
                                continue;
                            }
                            let header = r == 0;
                            let mut runs: Vec<TextRun> = Vec::with_capacity(line.spans.len());
                            for span in &line.spans {
                                let st = span.style;
                                // 代码段换等宽字体，但字号不单独改：`shape_line` 只吃一个
                                // 字号，同一行里混两种字号会被统一成前者
                                let mut f = if st.code {
                                    code_font.clone()
                                } else {
                                    base_font.clone()
                                };
                                // 表头整行加粗（和原来一致），格内 `**` 再叠一层也一样
                                f.weight = if header || st.bold {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::NORMAL
                                };
                                if st.italic {
                                    f.style = FontStyle::Italic;
                                }
                                if st.code {
                                    f.style = FontStyle::Normal;
                                }
                                let c: gpui::Hsla = rgb(th().text).into();
                                runs.push(TextRun {
                                    len: span.text.len(),
                                    font: f,
                                    color: c,
                                    background_color: if st.code {
                                        Some(rgb(th().inline_code_bg).into())
                                    } else {
                                        None
                                    },
                                    underline: if st.code {
                                        Some(UnderlineStyle {
                                            color: Some(c),
                                            thickness: px(1.0),
                                            wavy: false,
                                        })
                                    } else {
                                        None
                                    },
                                    strikethrough: if st.strike {
                                        Some(StrikethroughStyle {
                                            color: Some(c),
                                            // 1px 在 200% DPI 下几乎看不见，加粗一点
                                            thickness: px(1.6),
                                        })
                                    } else {
                                        None
                                    },
                                });
                            }
                            let shaped = window.text_system().shape_line(
                                SharedString::from(text),
                                font_px,
                                &runs,
                                None,
                            );
                            let x = t.geo.text_x(c, align, line.w);
                            let y =
                                br.top + t.geo.row_top(r) + t.geo.vpad + li as f32 * t.geo.cell_lh;
                            cells.push((
                                bounds.top() + px(y),
                                content_x + px(x),
                                shaped,
                                t.geo.cell_lh,
                            ));
                        }
                    }
                }
                // 光标 / 选区落在表格里：按 (行, 列, 格内偏移) 折算成二维坐标，
                // 因为表格不走文本行那套，得单独画。折行之后 y 还要带上行内第几行。
                let in_table = |b: &CaretBox| b.block == br.idx;
                if let Some(cb) = &plan.caret {
                    if in_table(cb) {
                        let (row, col, off) =
                            markdocs_core::layout::TableLayout::cell_at(&br.text, cb.byte);
                        let (dy, cx) = t.geo.caret_in_cell(
                            row,
                            col,
                            off,
                            &layout_metrics,
                            t.grid.align_of(col),
                        );
                        let cb_bounds = Bounds::new(
                            point(content_x + px(cx) - px(1.0), bounds.top() + px(br.top + dy)),
                            size(px(2.0), px(t.geo.cell_lh)),
                        );
                        caret_quad = Some(fill(cb_bounds, rgb(th().accent)));
                        caret_bounds = Some(cb_bounds);
                    }
                }
                if let Some(sel) = plan.selection.iter().find(|s| s.block == br.idx) {
                    let start = sel.range.start.min(br.text.len());
                    let end = sel.range.end.min(br.text.len());
                    let (r0, c0, o0) = markdocs_core::layout::TableLayout::cell_at(&br.text, start);
                    let (r1, c1, o1) = markdocs_core::layout::TableLayout::cell_at(&br.text, end);
                    let (dy0, x0) =
                        t.geo
                            .caret_in_cell(r0, c0, o0, &layout_metrics, t.grid.align_of(c0));
                    let (dy1, x1) =
                        t.geo
                            .caret_in_cell(r1, c1, o1, &layout_metrics, t.grid.align_of(c1));
                    let top = br.top + dy0;
                    let bottom = br.top + dy1 + t.geo.cell_lh;
                    bgs.push(fill(
                        Bounds::new(
                            point(content_x + px(x0.min(x1)), bounds.top() + px(top)),
                            size(px((x1 - x0).abs().max(2.0)), px((bottom - top).max(2.0))),
                        ),
                        rgb(th().selection),
                    ));
                }
                continue;
            }

            // 行间公式：核心已经把每个字形的位置算好了，这里只负责搬上去。
            // 分数线/根号横线是「没有字形」的绘制项，直接铺矩形。
            if let Some(m) = &br.math {
                let pad = layout_metrics.block_gap;
                let base_y = br.top + pad + m.asc;
                // 公式不缩进也不换行，居中摆放（和 Typora 一致）
                let avail = (col_right - content_x).as_f32();
                let off_x = ((avail - m.w) * 0.5).max(0.0);
                for it in &m.items {
                    match &it.glyph {
                        None => bgs.push(fill(
                            Bounds::new(
                                point(
                                    content_x + px(off_x + it.x),
                                    bounds.top() + px(base_y + it.y),
                                ),
                                size(px(it.w.max(1.0)), px(it.h.max(1.0))),
                            ),
                            rgb(th().text),
                        )),
                        Some(g) => {
                            let mut f = base_font.clone();
                            f.style = if g.italic {
                                FontStyle::Italic
                            } else {
                                FontStyle::Normal
                            };
                            let run = TextRun {
                                len: g.text.len(),
                                font: f.clone(),
                                color: rgb(th().text).into(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let shaped = window.text_system().shape_line(
                                SharedString::from(g.text.clone()),
                                px(g.size),
                                &[run],
                                None,
                            );
                            // 字形按基线摆：核心给的是「上沿 + 上沿到基线的距离」，
                            // 而 paint 的基线 = 原点 + (行高 - asc - desc)/2 + asc，
                            // 所以行高取字体真实 asc+desc、原点 = 上沿 + (asc核心 - asc字体)
                            let ts = window.text_system();
                            let fid = ts.resolve_font(&f);
                            let fa = ts.ascent(fid, px(g.size)).as_f32();
                            let fd = ts.descent(fid, px(g.size)).as_f32();
                            cells.push((
                                bounds.top() + px(base_y + it.y + it.asc - fa),
                                content_x + px(off_x + it.x),
                                shaped,
                                fa + fd,
                            ));
                        }
                    }
                }
                continue;
            }

            // Mermaid 图：核心给的是一圈圈折线和一堆字形，
            // 闭合的描边、开放的折线用 paint_path 画，箭头三角也是闭合形
            if let Some(d) = &br.diagram {
                let pad = layout_metrics.block_gap;
                let top = br.top + br.header + pad;
                let off_x = ((col_right - content_x).as_f32() - d.w).max(0.0) * 0.5;
                let base = point(content_x + px(off_x), bounds.top() + px(top));
                for s in &d.shapes {
                    if s.pts.len() < 2 {
                        continue;
                    }
                    let mut b = if s.fill {
                        PathBuilder::fill()
                    } else {
                        PathBuilder::stroke(px(if s.thick { 2.0 } else { 1.2 }))
                    };
                    if s.dashed {
                        b = b.dash_array(&[px(5.0), px(4.0)]);
                    }
                    b.move_to(base + gpui::point(px(s.pts[0].0), px(s.pts[0].1)));
                    for p in &s.pts[1..] {
                        b.line_to(base + gpui::point(px(p.0), px(p.1)));
                    }
                    if s.closed {
                        b.close();
                    }
                    if let Ok(p) = b.build() {
                        paths.push((p, rgb(th().diagram_line).into()));
                    }
                }
                for g in &d.glyphs {
                    let mut f = base_font.clone();
                    f.weight = if g.bold {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    };
                    let run = TextRun {
                        len: g.text.len(),
                        font: f.clone(),
                        color: rgb(th().text).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = window.text_system().shape_line(
                        SharedString::from(g.text.clone()),
                        px(g.size),
                        &[run],
                        None,
                    );
                    let ts = window.text_system();
                    let fid = ts.resolve_font(&f);
                    let fa = ts.ascent(fid, px(g.size)).as_f32();
                    let fd = ts.descent(fid, px(g.size)).as_f32();
                    cells.push((
                        bounds.top() + px(top + g.y - fa),
                        content_x + px(off_x + g.x),
                        shaped,
                        fa + fd,
                    ));
                }
                // paint 阶段才画：线的绘制要排在底色之后、文字之前
                continue;
            }

            let disp = build_display(br);
            // 链接区间换算到显示坐标：两端都取 before（不含插在该位置的幽灵标记），
            // 这样 `[` 和 `](url)` 在光标块里显示成灰标记，不会被染成蓝色下划线
            let link_spans: Vec<(usize, usize, u8)> = br
                .links
                .iter()
                .map(|l| {
                    let last = disp.before.len().saturating_sub(1);
                    // 0 普通链接 / 1 双链（指得到）/ 2 双链断链（找不到或重名）
                    let tag = if matches!(l.kind, markdocs_core::model::LinkKind::Wiki) {
                        match view.read(cx).palette.wiki_state(&l.href) {
                            crate::palette::WikiState::Missing
                            | crate::palette::WikiState::Ambiguous => 2,
                            _ => 1,
                        }
                    } else {
                        0
                    };
                    (
                        disp.before[l.start.min(last)],
                        disp.before[l.end.min(last)],
                        tag,
                    )
                })
                .chain(br.footnotes.iter().map(|(s, e, _)| {
                    // 脚注也一样用链接蓝：它是「可以点过去的引用」
                    let last = disp.before.len().saturating_sub(1);
                    (disp.before[(*s).min(last)], disp.before[(*e).min(last)], 0)
                }))
                .collect();
            // 代码块只做一次词法扫描，逐行切出着色区间
            let codelang = match br.kind {
                BlockKind::CodeFence(l) => Some(l),
                _ => None,
            };
            let tokens = if is_code {
                markdocs_core::highlight::code_tokens(codelang.flatten(), &br.text)
            } else {
                Vec::new()
            };
            for (li, lr) in br.lines.iter().enumerate() {
                let dy = lr.dy;
                let line_top = br.top + dy;
                let caret_h = fs() * LINE_RATIO * scale;

                // 逐片段 shape：每段自带 x 偏移，图片不参与排版（由 prepaint.images 单独画）。
                // 这是 "文字与行内图片同 baseline 混排" 的关键——一行不再是一个字符串。
                let mut shaped_pieces: Vec<(Piece, usize, usize, ShapedLine)> = Vec::new();
                if !br.text.is_empty() {
                    for p in &lr.pieces {
                        if let Piece::Text { start, end, .. } = *p {
                            let end = end.min(br.text.len());
                            if end <= start {
                                continue;
                            }
                            let (d0, d1) = disp.source_span(start, end);
                            if d0 >= d1 {
                                continue;
                            }
                            let slice = &disp.text[d0..d1];
                            // shape_line 遇到 '\n' 会 panic，一行一段的切分必须严谨
                            debug_assert!(
                                !slice.contains('\n'),
                                "shape_line 收到了换行：行切分出错了"
                            );
                            let runs = if is_code {
                                build_code_runs(&tokens, d0..d1, body_font)
                            } else {
                                build_runs(
                                    &disp,
                                    d0..d1,
                                    body_font,
                                    // 已完成的任务项整行灰掉，和勾选框一起表达「做完了」
                                    if matches!(br.kind, BlockKind::Task(true)) {
                                        rgb(th().muted).into()
                                    } else {
                                        // 不用 window.text_style()：那是窗口默认色，深色主题下还是黑的
                                        rgb(th().text).into()
                                    },
                                    font_px,
                                    &link_spans,
                                    // 标题整体加粗，和 Typora 的观感一致
                                    matches!(br.kind, BlockKind::Heading(_)),
                                )
                            };
                            let shaped = window.text_system().shape_line(
                                SharedString::from(slice.to_string()),
                                font_px,
                                &runs,
                                None,
                            );
                            shaped_pieces.push((*p, d0, d1, shaped));
                        }
                    }
                }

                // 选区
                for sel in &plan.selection {
                    if sel.block != br.idx {
                        continue;
                    }
                    for (p, d0, d1, shaped) in &shaped_pieces {
                        if let Piece::Text { start, end, x } = *p {
                            let a = sel.range.start.max(start);
                            let b = sel.range.end.min(end);
                            if b <= a {
                                continue;
                            }
                            let (s, e) = disp.source_span(a, b);
                            let s = s.max(*d0) - d0;
                            let e = e.min(*d1) - d0;
                            if e > s {
                                push_selection_quad(
                                    &mut selection_quads,
                                    shaped,
                                    s,
                                    e,
                                    content_x + px(x),
                                    bounds.top() + px(line_top),
                                    caret_h,
                                    rgb(th().selection),
                                );
                            }
                        }
                    }
                }

                // 查找命中：当前命中用橙色，其余用淡黄
                for (blk, range, is_cur) in &plan.hits {
                    if *blk != br.idx {
                        continue;
                    }
                    for (p, d0, d1, shaped) in &shaped_pieces {
                        if let Piece::Text { start, end, x } = *p {
                            let a = range.start.max(start);
                            let b = range.end.min(end);
                            if b <= a {
                                continue;
                            }
                            let (s, e) = disp.source_span(a, b);
                            let s = s.max(*d0) - d0;
                            let e = e.min(*d1) - d0;
                            if e > s {
                                push_selection_quad(
                                    &mut hit_quads,
                                    shaped,
                                    s,
                                    e,
                                    content_x + px(x),
                                    bounds.top() + px(line_top),
                                    caret_h,
                                    if *is_cur {
                                        rgb(th().hit_cur)
                                    } else {
                                        rgb(th().hit)
                                    },
                                );
                            }
                        }
                    }
                }

                // 光标
                if let Some(c) = &plan.caret {
                    if c.block == br.idx && c.byte >= lr.range.start && c.byte <= lr.range.end {
                        let mut cx: Option<f32> = None;
                        for (p, d0, d1, shaped) in &shaped_pieces {
                            if let Piece::Text { start, end, x } = *p {
                                if c.byte >= start && c.byte <= end {
                                    let ci = disp.caret_index(c.byte).clamp(*d0, *d1) - d0;
                                    cx = Some(x + shaped.x_for_index(ci).as_f32());
                                }
                            }
                        }
                        // 光标正好贴在图片上：取图片左沿或右沿
                        if cx.is_none() {
                            for p in &lr.pieces {
                                if let Piece::Image { pos, x, w, .. } = *p {
                                    if c.byte == pos {
                                        cx = Some(x);
                                    } else if c.byte >= pos + 3 {
                                        cx = Some(x + w + markdocs_core::layout::OBJ_HGAP);
                                    }
                                }
                            }
                        }
                        let cx = cx.unwrap_or(0.0);
                        // 组合串已经作为显示串的一段参与排版（`ime` seg），
                        // 这里的光标位置天然就在拼音末尾，不用再手动偏移
                        let b = Bounds::new(
                            point(content_x + px(cx), bounds.top() + px(line_top)),
                            size(px(2.0), px(caret_h)),
                        );
                        caret_bounds = Some(b);
                        caret_quad = Some(fill(b, rgb(th().accent)));
                    }
                }

                for (p, _d0, _d1, shaped) in shaped_pieces {
                    lines.push((line_top, p.x(), shaped, br.kind));
                }

                if li == 0 && !is_code {
                    // 整块相对版心再右移「嵌套层数 × NEST_STEP」，和正文同一个位移
                    let nest = br.indent as f32 * markdocs_core::layout::NEST_STEP;
                    if let Some(m) = marker_text(br.kind, br.indent) {
                        let run = TextRun {
                            len: m.len(),
                            font: base_font.clone(),
                            color: rgb(th().muted).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let sm = window.text_system().shape_line(
                            SharedString::from(m),
                            font_px,
                            &[run],
                            None,
                        );
                        // 多层引用的竖线比一个符号宽，得往左退，否则会压到正文
                        // 多层竖线：左缘固定，每层往右长一条，右端正好停在正文起点左侧
                        let shift = if br.kind == BlockKind::Quote {
                            nest - br.indent as f32 * fs() * 1.03
                        } else {
                            nest
                        };
                        markers.push((line_top, sm, shift));
                    }
                    // 任务列表：勾选框画在列表符号那一列，方形 + 已完成时打勾
                    if let BlockKind::Task(done) = br.kind {
                        let size_px = px(CHECK_SIZE);
                        let left = content_x - px(fs() * 1.6) + px(nest);
                        let top = bounds.top() + px(line_top) + px((br.lh - CHECK_SIZE) * 0.5);
                        let rect = Bounds::new(point(left, top), size(size_px, size_px));
                        check_quads.push(if done {
                            quad(
                                rect,
                                px(3.0),
                                rgb(th().accent),
                                px(1.0),
                                rgb(th().accent),
                                BorderStyle::Solid,
                            )
                        } else {
                            quad(
                                rect,
                                px(3.0),
                                rgb(th().on_accent),
                                px(1.5),
                                rgb(th().check_border),
                                BorderStyle::Solid,
                            )
                        });
                        task_boxes.push((br.idx, rect));
                        if done {
                            let run = TextRun {
                                len: "✓".len(),
                                font: base_font.clone(),
                                color: rgb(th().on_accent).into(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let sm = window.text_system().shape_line(
                                SharedString::from("✓"),
                                px(CHECK_SIZE - 1.0),
                                &[run],
                                None,
                            );
                            check_marks.push((point(left + px(1.5), top + px(0.5)), sm));
                        }
                    }
                }
            }
        }

        // 勾选框的命中区域交给视图层：鼠标按下时按窗口坐标直接比对，
        // 不用再从坐标反推「这是第几块的方框」
        let more = view.update(cx, |v, cx| {
            v.task_boxes = task_boxes;
            v.fold_boxes = fold_boxes;
            v.lang_boxes = lang_boxes;
            // 大文档打开时只排了首屏，剩下的在这里按帧预算补；
            // 还没排完就再要一帧（排完这一行就再也不进来了）
            let more = v.editor.warm(markdocs_core::editor::WARM_BUDGET_US);
            if more {
                cx.notify();
            }
            more
        });
        let _ = more;

        PrepaintState {
            lines,
            markers,
            bgs,
            caret: caret_quad,
            selection: selection_quads,
            hits: hit_quads,
            checks: check_quads,
            paths,
            cells,
            check_marks,
            outline_rows,
            inline_maths: plan
                .inline_maths
                .into_iter()
                .map(|(x, top, w, h, src)| (content_x + px(x), bounds.top() + px(top), w, h, src))
                .collect(),
            caret_bounds,
            images,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _rl: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let outline_open = self.view.read(cx).outline;
        let focus_handle = self.view.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        for q in prepaint.bgs.drain(..) {
            window.paint_quad(q);
        }

        // 图的线和箭头压在所有底色之上、文字之下
        for (path, color) in prepaint.paths.drain(..) {
            window.paint_path(path, color);
        }

        for (top, left, line, px_size) in prepaint.outline_rows.drain(..) {
            let _ = line.paint(point(left, top), px_size, TextAlign::Left, None, window, cx);
        }

        // 行内公式：和自己的行间公式共用一套「核心给位置、这里只搬上去」的画法
        for (left, top, _w, _h, src) in prepaint.inline_maths.drain(..) {
            let expr = markdocs_core::math::parse(&src);
            let metrics = self.view.read(cx).editor.layout.metrics().clone();
            let mb = markdocs_core::math::layout(&expr, &metrics, fs());
            let base_y = top + px(mb.asc);
            let mut mfont = font("Microsoft YaHei");
            for it in &mb.items {
                match &it.glyph {
                    None => window.paint_quad(fill(
                        Bounds::new(
                            point(left + px(it.x), base_y + px(it.y)),
                            size(px(it.w.max(1.0)), px(it.h.max(1.0))),
                        ),
                        rgb(th().text),
                    )),
                    Some(g) => {
                        mfont.style = if g.italic {
                            FontStyle::Italic
                        } else {
                            FontStyle::Normal
                        };
                        let run = TextRun {
                            len: g.text.len(),
                            font: mfont.clone(),
                            color: rgb(th().text).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let shaped = window.text_system().shape_line(
                            SharedString::from(g.text.clone()),
                            px(g.size),
                            &[run],
                            None,
                        );
                        let ts = window.text_system();
                        let fid = ts.resolve_font(&mfont);
                        let fa = ts.ascent(fid, px(g.size)).as_f32();
                        let fd = ts.descent(fid, px(g.size)).as_f32();
                        // 行盒顶 = 基线 - 字体 ascent，行盒高 = asc + desc：
                        // 这样 paint 时基线正好回到 `base_y + it.y + it.asc`
                        let _ = shaped.paint(
                            point(left + px(it.x), base_y + px(it.y + it.asc - fa)),
                            px(fa + fd),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }

        for (top, left, line, h) in prepaint.cells.drain(..) {
            let _ = line.paint(point(left, top), px(h), TextAlign::Left, None, window, cx);
        }

        for q in prepaint.checks.drain(..) {
            window.paint_quad(q);
        }
        let check_marks = std::mem::take(&mut prepaint.check_marks);
        for (at, line) in check_marks {
            let _ = line.paint(at, px(CHECK_SIZE - 1.0), TextAlign::Left, None, window, cx);
        }

        for q in prepaint.hits.drain(..) {
            window.paint_quad(q);
        }

        for q in prepaint.selection.drain(..) {
            window.paint_quad(q);
        }

        let content_x = bounds.left() + plan_content_left(bounds, outline_open);

        // 图片：块级图片与行内图片共用这条路径，区别只在 left/top 由排版给出
        for (dx, top, w, h, data) in prepaint.images.drain(..) {
            let rect = Bounds::new(
                point(content_x + px(dx), bounds.top() + px(top)),
                size(px(w), px(h)),
            );
            match data {
                Some(img) => {
                    let _ = window.paint_image(rect, rect, gpui::Corners::default(), img, 0, false);
                }
                // 加载失败也要占位，否则整块空白看起来像排版错乱
                None => window.paint_quad(fill(rect, rgb(th().code_bg))),
            }
        }

        for (top, x, line, kind) in prepaint.lines.drain(..) {
            let lh = px(fs() * LINE_RATIO * Metrics::scale_for(kind));

            let _ = line.paint(
                point(content_x + px(x), bounds.top() + px(top)),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        for (top, marker, nest) in prepaint.markers.drain(..) {
            let lh = px(fs() * LINE_RATIO);
            let _ = marker.paint(
                point(
                    content_x - px(fs() * 1.5) + px(nest),
                    bounds.top() + px(top),
                ),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        if let Some(q) = prepaint.caret.take() {
            window.paint_quad(q);
        }

        self.view.update(cx, |v, _| {
            v.last_caret = prepaint.caret_bounds.take();
        });
    }
}

/// 正文左沿。侧栏打开时先让出 `OUTLINE_W`，再在中线里居中——
/// 否则正文会被宽出来的窗口带着往右挪，看起来像"侧栏一开正文就跳"。
fn plan_content_left(bounds: Bounds<Pixels>, outline: bool) -> Pixels {
    let pad = if outline { OUTLINE_W } else { 0.0 };
    let w = bounds.size.width.as_f32() - pad;
    let avail = (w - 2.0 * MARGIN).clamp(280.0, CONTENT_WIDTH);
    px(pad + ((w - avail) / 2.0).max(24.0))
}

fn build_runs(
    disp: &BlockDisplay,
    range: Range<usize>,
    base_font: &gpui::Font,
    color: gpui::Hsla,
    font_px: Pixels,
    // 链接的显示区间（已由源区间换算过）；第三项 0 普通链接 / 1 双链 / 2 双链断链
    links: &[(usize, usize, u8)],
    // 标题块：整块按粗体排，行内 `**` 只是让它还是粗体
    heading: bool,
) -> Vec<TextRun> {
    let _ = font_px;
    let mut runs: Vec<TextRun> = Vec::new();
    for seg in &disp.segs {
        let s = seg.start.max(range.start);
        let e = seg.end.min(range.end);
        if e <= s {
            continue;
        }
        let mut f = base_font.clone();
        f.weight = if seg.style.bold || heading {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        f.style = if seg.style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        // 幽灵标记用灰字，和正文区分开；组合串用强调色 + 下划线表示「还没上屏」
        let c: gpui::Hsla = if seg.ime {
            rgb(th().accent).into()
        } else if seg.ghost {
            rgb(th().ghost).into()
        } else {
            color
        };
        // 一个样式段可能横跨链接边界，按链接再切一刀
        let mut p = s;
        while p < e {
            let link = if seg.ghost {
                None
            } else {
                links.iter().find(|(a, b, _)| p >= *a && p < *b).copied()
            };
            // 没有落在链接里时，也要在「下一个链接起点」处切一刀：
            // 否则整段普通文字会被一次性吃掉，段里的链接永远轮不到被染色
            let next_start = links
                .iter()
                .filter(|(a, _, _)| *a > p)
                .map(|(a, _, _)| *a)
                .min()
                .unwrap_or(e)
                .min(e);
            let end = link
                .map(|(_, b, _)| b.min(e))
                .unwrap_or(next_start)
                .max(p + 1)
                .min(e);
            let lc: gpui::Hsla = match link.map(|(_, _, t)| t) {
                // 双链用强调紫，和外部 URL 的蓝区分开；断链标红，一眼看出要修
                Some(1) => rgb(th().wiki_link).into(),
                Some(2) => rgb(th().danger).into(),
                Some(_) => rgb(th().accent).into(),
                None => c,
            };
            runs.push(TextRun {
                len: end - p,
                font: f.clone(),
                color: lc,
                background_color: if seg.style.code && !seg.ghost {
                    Some(rgb(th().inline_code_bg).into())
                } else {
                    None
                },
                underline: if seg.style.code || link.is_some() || seg.ime {
                    Some(UnderlineStyle {
                        color: Some(lc),
                        thickness: px(1.0),
                        wavy: false,
                    })
                } else {
                    None
                },
                strikethrough: if seg.style.strike {
                    Some(StrikethroughStyle {
                        color: Some(lc),
                        thickness: px(1.6),
                    })
                } else {
                    None
                },
            });
            p = end;
        }
    }
    runs
}

/// 代码块的词法着色：按 token 区间切成多段 TextRun，未覆盖处用普通代码色。
fn code_color(t: markdocs_core::CodeToken) -> gpui::Hsla {
    use markdocs_core::CodeToken::*;
    match t {
        Keyword => rgb(th().tok_kw).into(),
        Str => rgb(th().tok_str).into(),
        Comment => rgb(th().tok_comment).into(),
        Number => rgb(th().tok_number).into(),
        Type => rgb(th().tok_type).into(),
    }
}

fn build_code_runs(
    tokens: &[(usize, usize, markdocs_core::CodeToken)],
    range: Range<usize>,
    base_font: &gpui::Font,
) -> Vec<TextRun> {
    let default_color: gpui::Hsla = rgb(th().code_text).into();
    let mut runs: Vec<TextRun> = Vec::new();
    let push = |runs: &mut Vec<TextRun>, a: usize, b: usize, color: gpui::Hsla| {
        if b <= a {
            return;
        }
        runs.push(TextRun {
            len: b - a,
            font: base_font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    };
    let mut cur = range.start;
    for (s, e, t) in tokens {
        let (s, e) = ((*s).max(range.start), (*e).min(range.end));
        if e <= s {
            continue;
        }
        if s > cur {
            push(&mut runs, cur, s, default_color);
        }
        push(&mut runs, s.max(cur), e, code_color(*t));
        cur = cur.max(e);
    }
    if cur < range.end {
        push(&mut runs, cur, range.end, default_color);
    }
    runs
}

fn push_selection_quad(
    out: &mut Vec<PaintQuad>,
    shaped: &ShapedLine,
    s: usize,
    e: usize,
    content_x: Pixels,
    top: Pixels,
    lh: f32,
    color: gpui::Rgba,
) {
    let x0 = shaped.x_for_index(s);
    let x1 = shaped.x_for_index(e);
    out.push(fill(
        Bounds::new(point(content_x + x0, top), size(x1 - x0, px(lh))),
        color,
    ));
}

impl BlockRef {
    fn style_at(&self, byte: usize) -> MdStyle {
        let mut acc = 0usize;
        for r in &self.runs {
            if byte < acc + r.len {
                return r.style;
            }
            acc += r.len;
        }
        MdStyle::PLAIN
    }
}

/// 一块文本的「显示串」：正文 + 光标处插进来的语法标记。
///
/// 排版、光标、选区全部在这个显示坐标系里算，最后再由 `map` 换回源字节。
struct BlockDisplay {
    text: String,
    segs: Vec<Seg>,
    /// 源字节位置 → 该位置「之前」的显示偏移（不含插在这里的幽灵标记）
    before: Vec<usize>,
    /// 源字节位置 → 该位置「之后」的显示偏移（含幽灵标记）
    after: Vec<usize>,
}

struct Seg {
    start: usize,
    end: usize,
    style: MdStyle,
    ghost: bool,
    /// 输入法组合串：画正文色 + 强调色下划线（「还没上屏」的视觉约定）
    ime: bool,
}

impl BlockDisplay {
    /// 一段源区间对应的显示区间：起点不含幽灵标记，终点含
    fn source_span(&self, a: usize, b: usize) -> (usize, usize) {
        let last = self.before.len().saturating_sub(1);
        (self.before[a.min(last)], self.after[b.min(last)])
    }

    /// 光标位置：插在该位置的标记要落在光标左边
    fn caret_index(&self, byte: usize) -> usize {
        let last = self.after.len().saturating_sub(1);
        self.after[byte.min(last)]
    }
}

fn push_seg(segs: &mut Vec<Seg>, start: usize, end: usize, style: MdStyle, ghost: bool) {
    if let Some(last) = segs.last_mut() {
        if last.end == start && last.style == style && last.ghost == ghost && !last.ime {
            last.end = end;
            return;
        }
    }
    segs.push(Seg {
        start,
        end,
        style,
        ghost,
        ime: false,
    });
}

fn build_display(br: &BlockRef) -> BlockDisplay {
    let mut out = String::new();
    let mut segs: Vec<Seg> = Vec::new();
    let n = br.text.len();
    let mut before = vec![0usize; n + 1];
    let mut after = vec![0usize; n + 1];
    let mut gi = 0usize;
    let mut ime_done = false;
    let mut off = 0usize;
    loop {
        before[off] = out.len();
        while gi < br.ghost.len() && br.ghost[gi].0 <= off {
            let start = out.len();
            out.push_str(&br.ghost[gi].1);
            let end = out.len();
            push_seg(&mut segs, start, end, MdStyle::PLAIN, true);
            gi += 1;
        }
        // 组合串紧跟在幽灵标记后面（`**粗体**|拼音` 这种顺序才和光标对得上）
        if let Some((at, s)) = &br.ime {
            if !ime_done && *at <= off {
                let start = out.len();
                out.push_str(s);
                segs.push(Seg {
                    start,
                    end: out.len(),
                    style: MdStyle::PLAIN,
                    ghost: false,
                    ime: true,
                });
                ime_done = true;
            }
        }
        after[off] = out.len();
        if off >= n {
            break;
        }
        let ch = br.text[off..].chars().next().unwrap();
        let style = br.style_at(off);
        let start = out.len();
        out.push(ch);
        let len = ch.len_utf8();
        push_seg(&mut segs, start, out.len(), style, false);
        for k in off + 1..=off + len {
            if k <= n {
                before[k] = out.len();
                after[k] = out.len();
            }
        }
        off += len;
    }
    BlockDisplay {
        text: out,
        segs,
        before,
        after,
    }
}

impl EntityInputHandler for MarkDocs {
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
        // 改名浮层：字符写进新名字，不碰文档
        if self.rename_open {
            let t: String = new_text
                .chars()
                .filter(|c| *c != '\n' && *c != '\r')
                .collect();
            if !t.is_empty() {
                self.rename_buf.push_str(&t);
                cx.notify();
            }
            return;
        }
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
        if let Some(range) = range_utf16 {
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

impl Render for MarkDocs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 脏内容节流写草稿（同一版本不写、两版间隔 ≥3 秒），崩溃后能恢复
        self.maybe_write_draft();
        // 别的实例递过来的文件（双击第二个 .md 时走这里）：现在开成新标签。
        // `defer_in` 把动作推到本帧之后，避免在绘制中途改文档状态。
        for p in take_incoming() {
            let pb = std::path::PathBuf::from(p);
            cx.defer_in(window, move |v, window, cx| v.open_path(&pb, window, cx));
        }
        // 标题栏跟着「有无未保存改动」走，只在真的变了时才调一次系统 API
        let title = self.window_title();
        if title != self.title_cache {
            self.title_cache = title.clone();
            window.set_window_title(&title);
        }
        // 光标落在链接里时，状态栏直接报出目标地址（地址不在正文里，只能这样看到）
        let link_hint = self
            .editor
            .doc
            .blocks
            .get(self.editor.caret.block)
            .and_then(|b| {
                b.links
                    .iter()
                    .find(|l| self.editor.caret.byte >= l.start && self.editor.caret.byte <= l.end)
                    .map(|l| {
                        if matches!(l.kind, markdocs_core::model::LinkKind::Wiki) {
                            return format!("双链 → {}（Ctrl+点击跳转）", l.href);
                        }
                        // 长地址截一下，状态栏不该被一条 URL 撑满
                        let mut h: String = l.href.chars().take(52).collect();
                        if h.len() < l.href.len() {
                            h.push('…');
                        }
                        format!("链接 → {h}")
                    })
            });
        // 字数缓存：只在 revision 变化时重算。100 万字每帧全量数一遍足以把输入延迟拉起来。
        let words = if self.word_cache.0 == self.editor.revision {
            self.word_cache.1
        } else {
            let n = self.editor.word_count();
            self.word_cache = (self.editor.revision, n);
            n
        };
        let status_text = if self.palette.open {
            if self.path.is_none() {
                "快速打开：先保存当前文档才能按项目建索引 · Esc 关闭".to_string()
            } else {
                self.palette.status()
            }
        } else if self.replace_open {
            let n = self.search_hits.len();
            let cursor = if self.replace_focus == 1 { "▏" } else { "" };
            let find_mark = if self.replace_focus == 0 { "▏" } else { "" };
            if n == 0 {
                if self.search_query.is_empty() {
                    format!(
                        "替换 “{find_mark}” → “{}{cursor}” · 输入即找 · Tab 切换 · Esc 关闭",
                        self.replace_with
                    )
                } else {
                    format!(
                        "替换 “{}{find_mark}” → “{}{cursor}” · 无命中 · Tab 切换 · Esc 关闭",
                        self.search_query, self.replace_with
                    )
                }
            } else {
                format!(
                    "替换 “{}{find_mark}” → “{}{cursor}” · 命中 {}/{} · Enter 替换 · Ctrl+Enter 全部 · Tab 切换",
                    self.search_query,
                    self.replace_with,
                    self.search_cur + 1,
                    n
                )
            }
        } else if self.search_open {
            let n = self.search_hits.len();
            if n == 0 {
                format!("查找 “{}” · 无命中 · Esc 关闭", self.search_query)
            } else {
                format!(
                    "查找 “{}” · 命中 {}/{} · Enter 下一个 · Esc 关闭",
                    self.search_query,
                    self.search_cur + 1,
                    n
                )
            }
        } else if self.is_dirty() {
            "● 未保存 · Ctrl+S 保存".to_string()
        } else if let Some(h) = link_hint {
            h
        } else {
            self.status
                .clone()
                .unwrap_or_else(|| "Ctrl+S 保存".to_string())
        };
        let status_color = if self.search_open || self.replace_open {
            rgb(th().accent)
        } else if self.is_dirty() {
            rgb(th().dirty)
        } else {
            rgb(th().muted)
        };
        // 项目总字数：最多每 3 秒重算一次，不拖输入路径
        let project_words = if let Some(root) = self.project_root.clone() {
            let stale = self
                .project_words_at
                .map(|t| t.elapsed().as_secs() >= 3)
                .unwrap_or(true);
            if stale {
                self.project_words = status::project_word_count(&root);
                self.project_words_at = Some(std::time::Instant::now());
            }
            Some(self.project_words)
        } else {
            self.project_words_at = None;
            None
        };
        let words_summary = status::word_summary(words, project_words, self.is_dirty());
        let hint_shown = status::clip_hint(&status_text, 160);
        let this_entity = cx.entity();
        div()
            .track_focus(&self.focus_handle(cx))
            .key_context("MarkDocs")
            .cursor(CursorStyle::IBeam)
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(th().page))
            // 从资源管理器把 .md 拖进窗口就打开它。拖拽回调只给 `&mut App`，
            // 所以先攒一个 Entity 句柄，靠 `update` 回到视图里改状态。
            .on_drop::<gpui::ExternalPaths>(move |paths, window, cx| {
                if let Some(p) = paths.paths().first().cloned() {
                    this_entity.update(cx, |v, cx| v.open_path(&p, window, cx));
                }
            })
            .text_size(px(fs()))
            .line_height(px(fs() * LINE_RATIO))
            .font_family("Microsoft YaHei")
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete_forward))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::toggle_bold))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::replace_all))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::line_start))
            .on_action(cx.listener(Self::line_end))
            .on_action(cx.listener(Self::toggle_outline))
            .on_action(cx.listener(Self::outline_filter_start))
            .on_action(cx.listener(Self::toggle_theme))
            .on_action(cx.listener(Self::toggle_recent))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::zoom_reset))
            .on_action(cx.listener(Self::export_html))
            .on_action(cx.listener(Self::new_tab_action))
            .on_action(cx.listener(Self::close_tab_action))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(cx.listener(Self::toggle_palette))
            .on_action(cx.listener(Self::toggle_nav))
            .on_action(cx.listener(Self::toggle_export_panel))
            .on_action(cx.listener(Self::toggle_backlinks))
            .on_action(cx.listener(Self::open_rename))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(|this, e: &gpui::ScrollEvent, _w, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(20.0)).y) as f64;
                this.scroll_by(-dy, cx);
            }))
            // 顶部菜单栏：常驻，四组下拉（文件 / 编辑 / 视图 / 导出）+ 项目书名
            .child(
                div()
                    .w_full()
                    .h(px(30.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .bg(rgb(th().outline_bg))
                    .border_b_1()
                    .border_color(rgb(th().status_sep))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .w(px(menu::TITLE_W))
                            .pl_3()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(th().accent))
                                    .child("MarkDocs"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child(env!("CARGO_PKG_VERSION")),
                            ),
                    )
                    .children(menu::MENUS.iter().enumerate().map(|(i, (mid, label))| {
                        let mid = *mid;
                        let label = *label;
                        let active = self.open_menu == Some(mid);
                        div()
                            .id(format!("md-menu-{i}"))
                            .w(px(menu::BUTTON_W))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_sm()
                            .bg(rgb(if active {
                                th().code_bg
                            } else {
                                th().outline_bg
                            }))
                            .text_color(rgb(if active { th().accent } else { th().text }))
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(label)
                            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                                this.open_menu = if this.open_menu == Some(mid) {
                                    None
                                } else {
                                    Some(mid)
                                };
                                cx.notify();
                            }))
                    }))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("md-project-chip")
                            .px_2()
                            .py_1()
                            .mr_2()
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(th().muted))
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(if !self.project_title.is_empty() {
                                format!("项目 · {}", self.project_title)
                            } else {
                                String::new()
                            })
                            .on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| {
                                this.toggle_nav(&ToggleNav, window, cx);
                            })),
                    )
            )
            // 主体是左右分栏：左项目导航（有 project.md 才出现，可折叠）+ 右编辑区
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(if self.nav_visible() {
                        let cur = self.path.clone();
                        let mut col = div()
                            .w(px(nav::NAV_W))
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(rgb(th().outline_bg))
                            .border_r_1()
                            .border_color(rgb(th().status_sep))
                            .overflow_hidden()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .border_b_1()
                                    .border_color(rgb(th().status_sep))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(th().text))
                                            .child("项目"),
                                    )
                                    .child(
                                        div()
                                            .id("md-nav-collapse")
                                            .px_1()
                                            .rounded(px(4.0))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(rgb(th().muted))
                                            .hover(|s| s.bg(rgb(th().code_bg)))
                                            .child("收起")
                                            .on_click(cx.listener(
                                                |this, _: &gpui::ClickEvent, _, cx| {
                                                    this.nav_open = false;
                                                    cx.notify();
                                                },
                                            )),
                                    ),
                            );
                        for (i, e) in self.nav_nodes.iter().enumerate() {
                            let active =
                                !e.is_dir && cur.as_deref() == Some(e.path.as_path());
                            let row = div()
                                .id(format!("md-nav-{i}"))
                                .pl(px(12.0 + e.depth as f32 * 12.0))
                                .pr_2()
                                .py_1()
                                .flex()
                                .flex_row()
                                .items_center()
                                .text_sm()
                                .text_color(rgb(if active {
                                    th().accent
                                } else if e.is_dir {
                                    th().muted
                                } else {
                                    th().outline_text
                                }))
                                .bg(rgb(if active {
                                    th().code_bg
                                } else {
                                    th().outline_bg
                                }))
                                .child(if e.is_dir {
                                    format!("▸ {}", e.name)
                                } else {
                                    e.name.clone()
                                });
                            if e.is_dir {
                                col = col.child(row);
                            } else {
                                let p = e.path.clone();
                                col = col.child(row.cursor_pointer().hover(|s| {
                                    s.bg(rgb(th().code_bg))
                                }).on_click(cx.listener(
                                    move |this, _: &gpui::ClickEvent, window, cx| {
                                        this.open_path(&p, window, cx);
                                    },
                                )));
                            }
                        }
                        if self.nav_nodes.is_empty() {
                            col = col.child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child("项目里还没有 Markdown 文件"),
                            );
                        }
                        col
                    } else {
                        div()
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            // 标签栏：只在真的开了两个以上才占地方（单文档时不留一条空条）
                            .child(if self.tabs.len() > 1 {
                let entries = self.tab_entries();
                let mut bar = div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .bg(rgb(th().outline_bg))
                    .border_b_1()
                    .border_color(rgb(th().status_sep))
                    .overflow_hidden();
                for (i, (name, dirty)) in entries.into_iter().enumerate() {
                    let active = i == self.active_tab;
                    bar = bar.child(
                        div()
                            .id(format!("md-tab-{i}"))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .px_3()
                            .py_1()
                            .cursor_pointer()
                            .border_r_1()
                            .border_color(rgb(th().status_sep))
                            // 活动标签用页面底色「浮起来」，并在顶部压一条强调色
                            .bg(rgb(if active { th().page } else { th().outline_bg }))
                            .border_t_2()
                            .border_color(rgb(if active { th().accent } else { th().status_sep }))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(if active { th().text } else { th().outline_text }))
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(if dirty { th().dirty } else { th().muted }))
                                    .child(if dirty { "●" } else { "" }),
                            )
                            // 每个标签自带 ×：只关这一格
                            .child(
                                div()
                                    .id(format!("md-tab-x-{i}"))
                                    .px_1()
                                    .rounded_md()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .hover(|s| s.bg(rgb(th().status_sep)).text_color(rgb(th().text)))
                                    .child("×")
                                    .on_click(cx.listener(
                                        move |this, _: &gpui::ClickEvent, window, cx| {
                                            // 别让点击冒泡到标签本体去切标签
                                            cx.stop_propagation();
                                            this.close_tab_at(i, window, cx);
                                        },
                                    )),
                            )
                            // 拖动标签本身可以把这一格挪到别的标签位置上
                            .on_drag(
                                TabDrag {
                                    from: i,
                                    name: name.clone(),
                                },
                                |v: &TabDrag, _, _, cx| {
                                    let n = v.name.clone();
                                    cx.new(|_| TabGhost { name: n })
                                },
                            )
                            .on_drop(cx.listener(
                                move |this, d: &TabDrag, _window, cx| {
                                    this.move_tab(d.from, i, cx);
                                },
                            ))
                            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                                this.switch_tab(i);
                                cx.notify();
                            })),
                    );
                }
                bar
            } else {
                div()
            })
            // 正文和状态栏上下分栏：状态栏占自己的一行，不再浮在正文上
            .child(
                div()
                    .flex()
                    .flex_col()
                    // 标签栏占了顶部一条，正文这栏要自己撑满剩下高度
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            // 正文自己按源坐标绘制，超出可视区必须裁掉，否则会压到状态栏上
                            .overflow_hidden()
                            .child(DocElement { view: cx.entity() }),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3()
                            .py_1()
                            // 通栏不透明：正文末尾超出可视区的那截由这条状态栏盖住
                            .bg(rgb(th().page))
                            .border_t_1()
                            .border_color(rgb(th().status_sep))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .text_color(status_color)
                                    .child(hint_shown),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    // 字数与保存状态：本篇 / 项目 / 存没存
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(if self.is_dirty() {
                                                th().dirty
                                            } else {
                                                th().muted
                                            }))
                                            .child(words_summary),
                                    )
                                    // 「反馈」：状态栏右侧的常驻入口，点了拉起默认邮件客户端。
                                    // 这里没有内嵌反馈表单，也不上报任何数据——发不发、说什么由人决定。
                                    .child(
                                        div()
                                            .id("md-feedback")
                                            .text_sm()
                                            .text_color(rgb(th().muted))
                                            .cursor_pointer()
                                            .hover(|s| s.text_color(rgb(th().accent)))
                                            .child("反馈")
                                            .on_click(cx.listener(
                                                |this, _: &gpui::ClickEvent, _, cx| {
                                                    let subject = format!(
                                                        "MarkDocs 反馈（v{}）",
                                                        env!("CARGO_PKG_VERSION")
                                                    );
                                                    let url = format!(
                                                        "mailto:hi@markdocs.dev?subject={}",
                                                        urlencode(&subject)
                                                    );
                                                    match std::process::Command::new("cmd")
                                                        .args(["/C", "start", "", &url])
                                                        .spawn()
                                                    {
                                                        Ok(_) => {
                                                            this.status =
                                                                Some("已打开邮件客户端".into())
                                                        }
                                                        Err(e) => {
                                                            this.status = Some(format!(
                                                                "打不开邮件客户端：{e}"
                                                            ))
                                                        }
                                                    }
                                                    cx.notify();
                                                },
                                            )),
                                    ),
                            ),
                    ),
            )
        )
        )
            // 顶部菜单下拉：对齐对应菜单按钮，点条目执行，点正文收起
            .child(if let Some(id) = self.open_menu {
                let idx = menu::MENUS.iter().position(|(m, _)| *m == id).unwrap_or(0);
                let items = menu::items(id);
                let mut panel = div()
                    .id("md-menu-panel")
                    .w(px(248.0))
                    .py_1()
                    .rounded(px(8.0))
                    .bg(rgb(th().on_accent))
                    .border_1()
                    .border_color(rgb(th().status_sep))
                    .shadow_lg()
                    // 浮层不继承正文 1.75 倍行高，否则条目又高又稀，小窗口会溢出
                    .line_height(px(20.0))
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                for (i, it) in items.iter().enumerate() {
                    if it.sep_before {
                        panel = panel.child(div().h(px(1.0)).my_1().bg(rgb(th().status_sep)));
                    }
                    let act = it.action;
                    let label = it.label;
                    let shortcut = it.shortcut;
                    let mut row = div()
                        .id(format!("md-menu-item-{i}"))
                        .px_3()
                        .py_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .cursor_pointer()
                        .text_sm()
                        .text_color(rgb(th().text))
                        .hover(|s| s.bg(rgb(th().code_bg)))
                        .child(label.to_string());
                    if !shortcut.is_empty() {
                        row = row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(th().muted))
                                .child(shortcut.to_string()),
                        );
                    }
                    panel = panel.child(row.on_click(cx.listener(
                        move |this, _: &gpui::ClickEvent, window, cx| {
                            this.run_menu(act, window, cx);
                        },
                    )));
                }
                div()
                    .absolute()
                    .top(px(30.0))
                    .left(px(menu::dropdown_left(idx)))
                    .child(panel)
            } else {
                div()
            })
            // 导出面板（Ctrl+Shift+B）：列清各出口与说明，点一行即选路径导出
            .child(if self.export_panel_open && !self.pending_close {
                let rows: [(ExportJob, &str, &str); 6] = [
                    (
                        ExportJob::Html,
                        "HTML（整书）",
                        "单文件、图片内嵌，可直接打开或打印",
                    ),
                    (
                        ExportJob::Pdf,
                        "PDF（打印页）",
                        "生成打印页后在浏览器打印 / 另存为 PDF",
                    ),
                    (
                        ExportJob::Docx,
                        "Word（.docx）",
                        "标题 / 段落 / 列表 / 表格 / 图片 / 链接",
                    ),
                    (
                        ExportJob::Epub,
                        "EPUB 电子书",
                        "章节顺序、图片打包、包内互链",
                    ),
                    (
                        ExportJob::Site,
                        "静态网站",
                        "index.html + chapters/ + assets/",
                    ),
                    (
                        ExportJob::Publish,
                        "发布成网站…",
                        "生成站点并给出发布入口",
                    ),
                ];
                let scope = if self.project_root.is_some() {
                    format!(
                        "按项目《{}》整书导出；导出物不改写源 .md",
                        self.project_title
                    )
                } else {
                    "当前文档单独导出；导出物不改写源 .md".to_string()
                };
                let mut panel = div()
                    .w(px(560.0))
                    .p_4()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    // 面板内文字压回紧凑行高：窗口逻辑高度可能只有 ~500，六行说明要放得下
                    .line_height(px(22.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_lg()
                            .line_height(px(26.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(th().text))
                            .child("导出"),
                    )
                    .child(
                        div()
                            .pb_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child(scope),
                    );
                for (i, (job, title, desc)) in rows.into_iter().enumerate() {
                    panel = panel.child(
                        div()
                            .id(format!("md-export-{i}"))
                            .px_2()
                            .py_1()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(div().text_sm().text_color(rgb(th().text)).child(title))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child(desc),
                            )
                            .on_click(cx.listener(
                                move |this, _: &gpui::ClickEvent, window, cx| {
                                    this.export_panel_open = false;
                                    this.export_target(job, window, cx);
                                },
                            )),
                    );
                }
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.export_panel_open = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 关于：版本号 + 常用快捷键一览，点空白或「关闭」收起
            .child(if self.about_open && !self.pending_close {
                let shortcuts: [(&str, &str); 16] = [
                    ("保存", "Ctrl+S"),
                    ("另存为", "Ctrl+Shift+S"),
                    ("重命名（含改引用）", "Ctrl+Shift+M"),
                    ("查找", "Ctrl+F"),
                    ("查找替换", "Ctrl+H"),
                    ("快速打开", "Ctrl+P"),
                    ("反向链接", "Ctrl+Shift+I"),
                    ("切换标签", "Ctrl+Tab"),
                    ("新建 / 关闭标签", "Ctrl+N / Ctrl+W"),
                    ("项目导航", "Ctrl+Shift+N"),
                    ("篇内大纲", "Ctrl+Shift+O"),
                    ("导出面板", "Ctrl+Shift+B"),
                    ("导出 HTML", "Ctrl+Shift+E"),
                    ("切换主题", "Ctrl+T"),
                    ("撤销 / 重做", "Ctrl+Z / Ctrl+Shift+Z"),
                    ("字号", "Ctrl+= / Ctrl+- / Ctrl+0"),
                ];
                let mut panel = div()
                    .w(px(560.0))
                    .p_4()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    // 与导出面板同理：紧凑行高，小窗口里 12 条快捷键铺成两列才放得下
                    .line_height(px(20.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_lg()
                            .line_height(px(26.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(th().text))
                            .child(format!("MarkDocs {}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(
                        div()
                            .pb_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child("本地 Markdown 写作与成书导出 · 磁盘 .md 是权威源"),
                    );
                // 两列各 7 条：单列 14 行在 ~500 逻辑高的窗口里会顶出上下边
                let mut grid = div().flex().flex_row().gap_6().pb_1();
                for col in [&shortcuts[..7], &shortcuts[7..]] {
                    let mut c = div().flex().flex_col().flex_1().gap_1();
                    for (label, key) in col {
                        c = c.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(th().text))
                                        .child(*label),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(*key),
                                ),
                        );
                    }
                    grid = grid.child(c);
                }
                panel = panel.child(grid);
                panel = panel.child(
                    div()
                        .pt_2()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .child(
                            div()
                                .id("md-about-close")
                                .px_3()
                                .py_1()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .text_sm()
                                .text_color(rgb(th().on_accent))
                                .bg(rgb(th().accent))
                                .hover(|s| s.bg(rgb(th().accent_hover)))
                                .child("关闭")
                                .on_click(cx.listener(
                                    |this, _: &gpui::ClickEvent, _, cx| {
                                        this.about_open = false;
                                        cx.notify();
                                    },
                                )),
                        ),
                );
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.about_open = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 关窗确认层：盖在正文之上，三选一
            .child(if self.pending_close {
                let file_name = self
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "未命名文档".to_string());
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .child(
                        div()
                            .w(px(380.0))
                            .p_5()
                            .rounded(px(10.0))
                            .bg(rgb(th().on_accent))
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(th().text))
                                    .child("有未保存的改动"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child({
                                        let n = self.dirty_tab_count();
                                        if n > 1 {
                                            format!(
                                                "{file_name} 等 {n} 个标签还没保存，关闭会丢掉刚才的修改。"
                                            )
                                        } else {
                                            format!("{file_name} 还没保存，关闭会丢掉刚才的修改。")
                                        }
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("md-cancel")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(6.0))
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(th().text))
                                            .hover(|s| s.bg(rgb(th().code_bg)))
                                            .child("取消")
                                            .on_click(cx.listener(Self::confirm_cancel)),
                                    )
                                    .child(
                                        div()
                                            .id("md-discard")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(6.0))
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(th().danger))
                                            .hover(|s| s.bg(rgb(th().code_bg)))
                                            .child("不保存")
                                            .on_click(cx.listener(Self::confirm_discard)),
                                    )
                                    .child(
                                        div()
                                            .id("md-save-close")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(6.0))
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(th().on_accent))
                                            .bg(rgb(th().accent))
                                            .hover(|s| s.bg(rgb(th().accent_hover)))
                                            .child("保存并关闭")
                                            .on_click(cx.listener(Self::confirm_save_and_close)),
                                    ),
                            ),
                    )
            } else {
                div()
            })
            // 快速打开（Ctrl+P）：输入过滤，↑↓ 选，Enter 或点行打开
            .child(if self.palette.open && !self.show_recent && !self.pending_close {
                let mut panel = div()
                    .w(px(620.0))
                    .p_3()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child("快速打开"),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .text_color(if self.palette.query.is_empty() {
                                        rgb(th().muted)
                                    } else {
                                        rgb(th().text)
                                    })
                                    .child(if self.palette.query.is_empty() {
                                        "输入文件名 / 标题 / 正文".to_string()
                                    } else {
                                        format!("{}▏", self.palette.query)
                                    }),
                            ),
                    );
                let rows = self.palette.rows();
                if rows.is_empty() {
                    panel = panel.child(
                        div()
                            .py_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child(if self.path.is_none() {
                                "当前文档还没保存，先 Ctrl+S 再按 Ctrl+P"
                            } else {
                                "没有匹配的文件"
                            }),
                    );
                }
                for (i, (name, dir, snip, sel)) in rows.into_iter().enumerate() {
                    let target = self.palette.path_at(i);
                    let mut row = div()
                        .id(format!("md-palette-{i}"))
                        .flex()
                        .flex_col()
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(th().code_bg)))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(
                                    div()
                                        .text_base()
                                        .text_color(rgb(th().text))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(dir),
                                ),
                        );
                    if !snip.is_empty() {
                        row = row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(th().muted))
                                .child(snip),
                        );
                    }
                    if sel {
                        row = row.bg(rgb(th().code_bg));
                    }
                    if target.is_some() {
                        row = row.on_click(cx.listener(
                            move |this, _: &gpui::ClickEvent, window, cx| {
                                this.palette.cur = i;
                                if let Some(p) = this.palette.cur_path() {
                                    this.palette.close();
                                    this.open_path(&p, window, cx);
                                }
                            },
                        ));
                    }
                    panel = panel.child(row);
                }
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.palette.close();
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 反链面板（Ctrl+Shift+I）：列出引用本文的每一处，↑↓ 选、Enter 打开
            .child(if self.palette.backlinks_open && !self.pending_close {
                let mut panel = div()
                    .w(px(620.0))
                    .p_3()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child("反链"),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .text_color(rgb(th().text))
                                    .child(format!(
                                        "{} 处引用",
                                        self.palette.backlinks.len()
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child("Ctrl+Shift+I 或 Esc 关闭"),
                            ),
                    );
                let rows = self.palette.backlink_rows();
                if rows.is_empty() {
                    panel = panel.child(
                        div()
                            .py_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child("没有其他笔记引用本文"),
                    );
                }
                for (i, (name, where_, snip, sel)) in rows.into_iter().enumerate() {
                    let mut row = div()
                        .id(format!("md-backlink-{i}"))
                        .flex()
                        .flex_col()
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(th().code_bg)))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(
                                    div()
                                        .text_base()
                                        .text_color(rgb(th().wiki_link))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(where_),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(th().muted))
                                .child(snip),
                        );
                    if sel {
                        row = row.bg(rgb(th().code_bg));
                    }
                    row = row.on_click(cx.listener(
                        move |this, _: &gpui::ClickEvent, window, cx| {
                            this.palette.backlink_cur = i;
                            this.open_backlink(window, cx);
                        },
                    ));
                    panel = panel.child(row);
                }
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.palette.backlinks_open = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 改名浮层（Ctrl+Shift+M）：输入新名字，回车确认
            .child(if self.rename_open && !self.pending_close {
                let panel = div()
                    .w(px(520.0))
                    .p_3()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child("重命名"),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .text_color(rgb(th().text))
                                    .child(format!("{}▏.md", self.rename_buf)),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(th().muted))
                            .child(if self.palette.ready() {
                                "全库指向这个名字的双链与链接会一起改 · Enter 确认 · Esc 取消"
                            } else {
                                "还没有索引：只改文件名，引用不会被改写"
                            }),
                    );
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.rename_open = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 最近打开浮层：盖一层遮罩，点空白处关掉，点一行就打开那个文件
            .child(if self.show_recent && !self.pending_close {
                let mut panel = div()
                    .w(px(540.0))
                    .p_4()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(th().text))
                            .child("最近打开"),
                    )
                    .child(
                        div()
                            .pb_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child("点一行打开；Ctrl+Shift+R 或点空白处收起"),
                    );
                for (i, p) in self.recent.iter().take(RECENT_MAX).enumerate() {
                    let target = p.clone();
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string());
                    let dir = p
                        .parent()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default();
                    panel = panel.child(
                        div()
                            .id(format!("md-recent-{i}"))
                            .flex()
                            .flex_col()
                            .px_2()
                            .py_1()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(
                                div()
                                    .text_base()
                                    .text_color(rgb(th().text))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child(dir),
                            )
                            .on_click(cx.listener(
                                move |this, _: &gpui::ClickEvent, window, cx| {
                                    this.open_path(&target, window, cx);
                                },
                            )),
                    );
                }
                if self.recent.is_empty() {
                    panel = panel.child(
                        div()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child("还没有打开过文件"),
                    );
                }
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.show_recent = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 代码块语言菜单：点语言标签弹出，点一项就换，点空白处收起
            .child(if let Some(idx) = self.lang_menu {
                let mut panel = div()
                    .w(px(300.0))
                    .p_3()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(th().text))
                            .child("代码块语言"),
                    );
                let cur = self
                    .editor
                    .doc
                    .blocks
                    .get(idx)
                    .and_then(|b| b.fence_info.clone())
                    .unwrap_or_default();
                // 两列排：17 个语言竖着排会把面板顶出屏幕
                let mut grid = div().flex().flex_row().gap_1();
                let mut col = div().flex().flex_col().gap_1().w(px(140.0));
                for (i, (label, name)) in LANGUAGES.iter().enumerate() {
                    let name_owned = name.to_string();
                    let picked = cur.eq_ignore_ascii_case(name);
                    let item = div()
                        .id(format!("md-lang-{i}"))
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .text_sm()
                        .text_color(if picked {
                            rgb(th().accent)
                        } else {
                            rgb(th().text)
                        })
                        .hover(|s| s.bg(rgb(th().code_bg)))
                        .child(*label)
                        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                            this.set_lang(idx, Some(&name_owned), cx);
                        }));
                    col = col.child(item);
                    if i == LANGUAGES.len() / 2 {
                        grid = grid.child(col);
                        col = div().flex().flex_col().gap_1().w(px(140.0));
                    }
                }
                grid = grid.child(col);
                panel = panel.child(grid);
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.lang_menu = None;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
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
        line_ratio: LINE_RATIO,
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
    Editor::new(doc, metrics)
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
    // 两个只动注册表的开关：做完就退，不用起窗口
    // `--take-over` 额外做一件事：删掉 UserChoice（系统用它记「.md 默认给谁」）。
    // 那个键带系统哈希、写不进去，但**删掉**是允许的——删了之后系统就退回看
    // HKCU\Software\Classes\.md，也就是我们的 ProgID。代价是会顶掉原来那个默认程序，
    // 所以不放在 --register 里默认干，得用户自己点名要。
    let argv: Vec<String> = std::env::args().skip(1).collect();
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
    // 主题与字号：命令行环境变量优先（截图取证用），否则读上次的选择
    let (saved_dark, saved_font) = ui_load();
    match std::env::var("MARKDOCS_DARK") {
        Ok(v) => DARK_MODE.store(v != "0", Ordering::Relaxed),
        Err(_) => {
            if let Some(d) = saved_dark {
                DARK_MODE.store(d, Ordering::Relaxed);
            }
        }
    }
    if let Ok(v) = std::env::var("MARKDOCS_FONT") {
        if let Ok(f) = v.trim().parse::<f32>() {
            set_fs(f.clamp(FONT_MIN, FONT_MAX));
        }
    } else if let Some(f) = saved_font {
        set_fs(f);
    }
    application().run(|cx: &mut App| {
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
            if f.is_empty() {
                None
            } else {
                Some((f, a))
            }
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
                    if f.is_empty() {
                        None
                    } else {
                        Some((f, a))
                    }
                })
        } else {
            None
        };

        // 启动参数走与「打开文件」同一套逻辑：Word/PDF/HTML 先转 Markdown，
        // 落盘目标换成同名 .md（以前这里直接 read_to_string，二进制文件读不出就
        // 退回示例文档，Ctrl+S 会把示例文档写回原文件——踩过这个坑）
        let (source, path, start_note) = match arg_path.as_ref().and_then(|p| load_source(p).ok()) {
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

        cx.bind_keys([
            KeyBinding::new("backspace", Backspace, None),
            KeyBinding::new("delete", DeleteForward, None),
            KeyBinding::new("enter", InsertNewline, None),
            KeyBinding::new("left", MoveLeft, None),
            KeyBinding::new("right", MoveRight, None),
            KeyBinding::new("up", MoveUp, None),
            KeyBinding::new("down", MoveDown, None),
            KeyBinding::new("shift-left", SelectLeft, None),
            KeyBinding::new("shift-right", SelectRight, None),
            KeyBinding::new("ctrl-a", SelectAll, None),
            KeyBinding::new("ctrl-z", Undo, None),
            KeyBinding::new("ctrl-shift-z", Redo, None),
            KeyBinding::new("ctrl-b", ToggleBold, None),
            KeyBinding::new("ctrl-s", Save, None),
            KeyBinding::new("ctrl-shift-s", SaveAs, None),
            KeyBinding::new("ctrl-o", OpenFile, None),
            KeyBinding::new("ctrl-f", Find, None),
            KeyBinding::new("ctrl-h", Replace, None),
            KeyBinding::new("ctrl-enter", ReplaceAll, None),
            KeyBinding::new("escape", Escape, None),
            KeyBinding::new("tab", Indent, None),
            KeyBinding::new("shift-tab", Outdent, None),
            KeyBinding::new("home", LineStart, None),
            KeyBinding::new("end", LineEnd, None),
            KeyBinding::new("ctrl-shift-o", ToggleOutline, None),
            KeyBinding::new("ctrl-shift-l", OutlineFilter, None),
            KeyBinding::new("ctrl-t", ToggleTheme, None),
            KeyBinding::new("ctrl-shift-r", ToggleRecent, None),
            KeyBinding::new("ctrl-shift-e", ExportHtml, None),
            KeyBinding::new("ctrl-=", ZoomIn, None),
            KeyBinding::new("ctrl--", ZoomOut, None),
            KeyBinding::new("ctrl-0", ZoomReset, None),
            KeyBinding::new("ctrl-n", NewTab, None),
            KeyBinding::new("ctrl-w", CloseTab, None),
            KeyBinding::new("ctrl-tab", NextTab, None),
            KeyBinding::new("ctrl-shift-tab", PrevTab, None),
            KeyBinding::new("ctrl-p", TogglePalette, None),
            KeyBinding::new("ctrl-shift-b", ToggleExportPanel, None),
            KeyBinding::new("ctrl-shift-n", ToggleNav, None),
            KeyBinding::new("ctrl-shift-i", ToggleBacklinks, None),
            KeyBinding::new("ctrl-shift-m", RenameFile, None),
        ]);

        let bounds = Bounds::centered(None, size(px(700.0), px(462.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(title.clone().into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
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
                    selecting: false,
                    path: path.clone(),
                    status: start_note.clone(),
                    saved_rev: 0,
                    title_cache: title.clone(),
                    images: HashMap::new(),
                    image_budget: IMAGE_DECODE_PER_FRAME,
                    image_pending: Vec::new(),
                    base_dir: base_dir.clone(),
                    pending_close: false,
                    force_close: false,
                    search_open: false,
                    palette: palette::Palette::default(),
                    search_query: String::new(),
                    search_hits: Vec::new(),
                    search_cur: 0,
                    replace_open: false,
                    replace_with: String::new(),
                    rename_open: false,
                    rename_buf: String::new(),
                    replace_focus: 0,
                    task_boxes: Vec::new(),
                    fold_boxes: Vec::new(),
                    lang_boxes: Vec::new(),
                    lang_menu: None,
                    outline: std::env::var("MARKDOCS_OUTLINE")
                        .map(|v| v != "0")
                        .unwrap_or(false),
                    // MARKDOCS_OUTLINE_FILTER="词"：直接带着过滤词把侧栏摆出来
                    outline_filter: std::env::var("MARKDOCS_OUTLINE_FILTER").unwrap_or_default(),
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
                    disk_seen: path
                        .as_ref()
                        .and_then(|p| mtime_of(p).map(|m| (p.clone(), m))),
                    confirm_overwrite: false,
                    draft_last: None,
                    word_cache: (u64::MAX, 0),
                    open_menu: None,
                    export_panel_open: std::env::var("MARKDOCS_EXPORT_PANEL")
                        .map(|v| v == "1")
                        .unwrap_or(false),
                    about_open: std::env::var("MARKDOCS_ABOUT")
                        .map(|v| v == "1")
                        .unwrap_or(false),
                    nav_open: std::env::var("MARKDOCS_NAV")
                        .map(|v| v != "0")
                        .unwrap_or(true),
                    project_root: None,
                    project_title: String::new(),
                    nav_nodes: Vec::new(),
                    project_words: 0,
                    project_words_at: None,
                });
                // 启动即探测项目根并写一次会话：只开一个文件时也要留痕，
                // 否则「开一个文件 → 关掉 → 再双击 exe」这条最常见的路径恢复不出来
                view.update(cx, |v, _| {
                    v.sync_project();
                    v.save_session();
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
                // 单实例：起一个后台监听线程，收别的实例递过来的文件路径。
                // 收到的路径先落进全局队列，由 `render` 每帧取走——只有那里
                // 同时拿得到 `Window` 和 `Context`，`open_path` 才建得出编辑器。
                serve_instance_queue(incoming_queue());
                // 队列里有东西就叫醒窗口：窗口最小化或屏幕锁着时 GPUI 不会重绘，
                // 只靠 render 消费会让「双击第二个文件」看起来像没反应。
                {
                    let wake_view = view.clone();
                    cx.spawn(async move |cx: &mut gpui::AsyncApp| loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(200))
                            .await;
                        if has_incoming() {
                            wake_view.update(cx, |_v, cx| cx.notify());
                        }
                    })
                    .detach();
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
                // 调试入口：MARKDOCS_FOLD="0,3" 启动即折叠这些代码块（鼠标点击注入不进来，
                // 折叠态只能这样截图）；MARKDOCS_LANG="0=rust,2=sql" 启动即给这些块换语言
                if let Ok(spec) = std::env::var("MARKDOCS_FOLD") {
                    view.update(cx, |v, cx| {
                        for part in spec.split(',') {
                            if let Ok(idx) = part.trim().parse::<usize>() {
                                v.editor.toggle_fold(idx);
                            }
                        }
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
                // 调试入口：MARKDOCS_RENAME=1 启动即打开改名浮层（截图用）
                if std::env::var("MARKDOCS_RENAME").is_ok() {
                    view.update(cx, |v, cx| {
                        if let Some(p) = v.path.clone() {
                            v.palette.sync_doc(&p);
                            v.rename_buf = p
                                .file_stem()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                            v.rename_open = true;
                            v.status = Some("输入新文件名 · Enter 确认 · Esc 取消".to_string());
                        }
                        cx.notify();
                    });
                }
                // 调试入口：MARKDOCS_MENU="file|edit|view|export" 启动即展开对应菜单
                // （菜单截图用；合成点击在 CI 里打不到真实窗口）
                if let Ok(spec) = std::env::var("MARKDOCS_MENU") {
                    view.update(cx, |v, cx| {
                        v.open_menu = match spec.trim().to_ascii_lowercase().as_str() {
                            "file" | "文件" => Some(menu::MenuId::File),
                            "edit" | "编辑" => Some(menu::MenuId::Edit),
                            "view" | "视图" => Some(menu::MenuId::View),
                            "export" | "导出" => Some(menu::MenuId::Export),
                            _ => None,
                        };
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
                view
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_state_roundtrips_through_disk() {
        // 用 MARKDOCS_UI_FILE 指到临时文件，别动用户真实的那份
        let dir = std::env::temp_dir().join(format!("markdocs-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("ui.txt");
        std::env::set_var("MARKDOCS_UI_FILE", &f);

        DARK_MODE.store(true, Ordering::Relaxed);
        set_fs(21.0);
        ui_save();
        let (dark, font) = ui_load();
        assert_eq!(dark, Some(true));
        assert_eq!(font, Some(21.0));

        // 越界值要夹回可调范围，别让手改过的文件把界面搞坏
        std::fs::write(&f, "dark=0\nfont=999\n").unwrap();
        let (dark, font) = ui_load();
        assert_eq!(dark, Some(false));
        assert_eq!(font, Some(FONT_MAX));

        DARK_MODE.store(false, Ordering::Relaxed);
        set_fs(FONT_SIZE);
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

        // 4 行、视口 3 行：高亮第 3 行时往下滚 1 行
        assert_eq!(outline_follow(Some(3), 4, 3.0, 0.0), 1.0);
        // 高亮第 0 行时滚回顶部
        assert_eq!(outline_follow(Some(0), 4, 3.0, 1.0), 0.0);
        // 列表装得下就永远不滚
        assert_eq!(outline_follow(Some(3), 4, 8.0, 2.0), 0.0);
        // 过滤后只剩 2 行、之前滚过 5 行：夹回 0
        assert_eq!(outline_follow(None, 2, 3.0, 5.0), 0.0);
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
        std::env::set_var("MARKDOCS_RECENT_FILE", &store);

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

    #[test]
    fn task_box_hit_test_picks_the_right_block() {
        let boxes = vec![
            (
                3,
                Bounds::new(point(px(40.0), px(100.0)), size(px(13.0), px(13.0))),
            ),
            (
                7,
                Bounds::new(point(px(40.0), px(140.0)), size(px(13.0), px(13.0))),
            ),
        ];
        assert_eq!(task_box_at(&boxes, point(px(45.0), px(105.0))), Some(3));
        assert_eq!(task_box_at(&boxes, point(px(45.0), px(145.0))), Some(7));
        assert_eq!(
            task_box_at(&boxes, point(px(60.0), px(105.0))),
            None,
            "方框右边不算点中"
        );
    }

    #[test]
    fn outline_row_index_maps_y_to_row_without_drifting() {
        // 顶部留白内不算任何一行
        assert_eq!(outline_row_index(0.0, 3), None);
        assert_eq!(outline_row_index(OUTLINE_TOP - 1.0, 3), None);
        // 第一行的上下边界
        assert_eq!(outline_row_index(OUTLINE_TOP + 1.0, 3), Some(0));
        assert_eq!(
            outline_row_index(OUTLINE_TOP + OUTLINE_ROW_H - 1.0, 3),
            Some(0)
        );
        assert_eq!(
            outline_row_index(OUTLINE_TOP + OUTLINE_ROW_H + 1.0, 3),
            Some(1)
        );
        // 超出最后一行
        assert_eq!(
            outline_row_index(OUTLINE_TOP + OUTLINE_ROW_H * 5.0, 3),
            None
        );
    }

    /// 回归：链接落在普通样式段中间时，必须被切出一道独立的 run。
    ///
    /// 之前 `build_runs` 只在「当前位置就是链接起点」时才切，普通段落一口气
    /// 整段吞掉，链接永远不会染色——界面上表现为链接全是黑字，而且不报错。
    #[test]
    fn link_inside_plain_segment_gets_its_own_run() {
        let text = "看文档吧";
        let br = BlockRef {
            idx: 0,
            top: 0.0,
            kind: BlockKind::Paragraph,
            indent: 0,
            text: text.to_string(),
            runs: vec![markdocs_core::model::Run {
                len: text.len(),
                style: markdocs_core::model::Style::PLAIN,
            }],
            links: vec![markdocs_core::model::InlineLink {
                start: 3,
                end: 9,
                href: "https://x.dev".into(),
                kind: markdocs_core::model::LinkKind::Inline,
            }],
            footnotes: Vec::new(),
            lines: Vec::new(),
            ghost: Vec::new(),
            ime: None,
            lh: 29.75,
            header: 0.0,
            folded: false,
            fence_info: None,
            math: None,
            diagram: None,
            table: None,
        };
        let disp = build_display(&br);
        let spans: Vec<(usize, usize, u8)> = br
            .links
            .iter()
            .map(|l| {
                let last = disp.before.len().saturating_sub(1);
                (
                    disp.before[l.start.min(last)],
                    disp.before[l.end.min(last)],
                    0,
                )
            })
            .collect();
        let font = font("Microsoft YaHei");
        let runs = build_runs(
            &disp,
            0..disp.text.len(),
            &font,
            rgb(th().text).into(),
            px(17.0),
            &spans,
            false,
        );
        // 把 run 摊平回字符区间，找出被染成链接蓝的那几段
        let mut acc = 0usize;
        let mut linked = Vec::new();
        for r in &runs {
            if r.color == rgb(th().accent).into() {
                linked.push(acc..acc + r.len);
            }
            acc += r.len;
        }
        assert_eq!(linked, vec![3..9], "链接区间要自成一段");
        assert_eq!(acc, disp.text.len(), "run 长度必须铺满整行");
    }

    /// 输入法组合串要真的进显示串（才能占宽度、把后文推开），
    /// 而且排在幽灵标记之后、光标之前。
    #[test]
    fn ime_text_joins_the_display_string() {
        let text = "ab";
        let br = BlockRef {
            idx: 0,
            top: 0.0,
            kind: BlockKind::Paragraph,
            indent: 0,
            text: text.to_string(),
            runs: vec![markdocs_core::model::Run {
                len: text.len(),
                style: markdocs_core::model::Style::PLAIN,
            }],
            links: Vec::new(),
            footnotes: Vec::new(),
            lines: Vec::new(),
            ghost: vec![(1, "**".to_string())],
            ime: Some((1, "zh".to_string())),
            lh: 29.75,
            header: 0.0,
            folded: false,
            fence_info: None,
            math: None,
            diagram: None,
            table: None,
        };
        let disp = build_display(&br);
        assert_eq!(disp.text, "a**zhb", "顺序应是 标记 → 拼音 → 后文");
        assert_eq!(disp.caret_index(1), 5, "光标要落在拼音末尾，不是标记后面");
        let seg = disp.segs.iter().find(|s| s.ime).expect("组合串要自成一段");
        assert_eq!(&disp.text[seg.start..seg.end], "zh");
        assert!(!seg.ghost, "组合串不是幽灵标记：它要用正文色 + 下划线");

        // 再渲染一遍 run：组合串那段必须带下划线且是强调色
        let font = font("Microsoft YaHei");
        let runs = build_runs(
            &disp,
            0..disp.text.len(),
            &font,
            rgb(th().text).into(),
            px(17.0),
            &[],
            false,
        );
        let ime_run = runs
            .iter()
            .find(|r| r.underline.is_some() && !r.font.weight.eq(&FontWeight::BOLD))
            .expect("组合串要有下划线");
        assert_eq!(ime_run.len, 2);
        assert_eq!(ime_run.color, rgb(th().accent).into());
    }
}
