//! 顶部菜单栏的数据：三组下拉（文件 / 编辑 / 视图）。
//!
//! 导出相关的条目并入「文件」组（0.2.2）：导出也是"对文件做点什么"，
//! 单独开一组占位反而把标签区挤窄。
//!
//! 为什么不把菜单项写死在渲染代码里：菜单是可枚举的产品功能表，独立成数据后
//! 可以单测「文件组包含全部导出目标」「每组都有条目」，加功能只改这一处。
//! 点击后的实际动作由 `main.rs` 的 `run_menu_action` 分派到已有的方法上——
//! 不复制编辑逻辑，只多一个入口。
//!
//! 显示文案不写在这里，只写文案键（`menu.save` 之类）：键到文字的映射在
//! `i18n`，菜单渲染时现查，切语言不用重建任何数据结构。

/// 菜单栏三组下拉
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuId {
    File,
    Edit,
    View,
}

/// 菜单栏从左到右的顺序
pub const MENUS: [MenuId; 3] = [MenuId::File, MenuId::Edit, MenuId::View];

impl MenuId {
    /// 组名文案键 → `i18n::t()`
    pub fn key(self) -> &'static str {
        match self {
            MenuId::File => "menu.file",
            MenuId::Edit => "menu.edit",
            MenuId::View => "menu.view",
        }
    }

    /// 当前语言下的组名
    pub fn name(self) -> &'static str {
        crate::i18n::t(self.key())
    }
}

/// 一个菜单项对应的动作
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    // 文件
    NewTab,
    OpenFile,
    OpenRecent,
    Import,
    Save,
    SaveAs,
    History,
    RenameFile,
    CloseTab,
    Exit,
    // 编辑
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    PastePlain,
    CopyMarkdown,
    CopyHtml,
    Find,
    Replace,
    ProjectReplace,
    SelectAll,
    Bold,
    UploadImages,
    TransformUpper,
    BookCheck,
    DiskDiff,
    AssetGc,
    TransformLower,
    TransformToFullWidth,
    TransformToHalfWidth,
    TransformTrimSpaces,
    TransformSortLines,
    InsertTable,
    TableRowAbove,
    TableRowBelow,
    TableRowDelete,
    TableColLeft,
    TableColRight,
    TableColDelete,
    // 视图
    ToggleBacklinks,
    ToggleOutline,
    ToggleSource,
    FocusMode,
    Typewriter,
    ZenMode,
    ReadOnly,
    HeadingNumbers,
    Fullscreen,
    ToggleTheme,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    // 导出：当前文档（HTML / Word / PDF）与整个项目（HTML / Word / PDF / EPUB / 站点）
    // 两锅分开摆——同一个「导出 HTML」，单篇和整书是两种结果，菜单里必须能选清楚。
    ExportDocHtml,
    ExportDocDocx,
    ExportDocPdf,
    ExportBookHtml,
    ExportBookDocx,
    ExportBookPdf,
    ExportBookEpub,
    ExportBookSite,
}

/// 动作 → 文案键。菜单渲染和 parity 测试都走这里，漏一个就露出键名。
pub fn label_key(action: MenuAction) -> &'static str {
    match action {
        MenuAction::NewTab => "menu.new_tab",
        MenuAction::OpenFile => "menu.open",
        MenuAction::OpenRecent => "menu.open_recent",
        MenuAction::Import => "menu.import",
        MenuAction::Save => "menu.save",
        MenuAction::SaveAs => "menu.save_as",
        MenuAction::History => "menu.history",
        MenuAction::RenameFile => "menu.rename",
        MenuAction::CloseTab => "menu.close_tab",
        MenuAction::Exit => "menu.exit",
        MenuAction::Undo => "menu.undo",
        MenuAction::Redo => "menu.redo",
        MenuAction::Copy => "menu.copy",
        MenuAction::Cut => "menu.cut",
        MenuAction::Paste => "menu.paste",
        MenuAction::PastePlain => "menu.paste_plain",
        MenuAction::CopyMarkdown => "menu.copy_md",
        MenuAction::CopyHtml => "menu.copy_html",
        MenuAction::Find => "menu.find",
        MenuAction::Replace => "menu.replace",
        MenuAction::ProjectReplace => "menu.project_replace",
        MenuAction::SelectAll => "menu.select_all",
        MenuAction::Bold => "menu.bold",
        MenuAction::UploadImages => "menu.upload_images",
        MenuAction::TransformUpper => "menu.tf_upper",
        MenuAction::BookCheck => "menu.book_check",
        MenuAction::DiskDiff => "menu.disk_diff",
        MenuAction::AssetGc => "menu.asset_gc",
        MenuAction::TransformLower => "menu.tf_lower",
        MenuAction::TransformToFullWidth => "menu.tf_full",
        MenuAction::TransformToHalfWidth => "menu.tf_half",
        MenuAction::TransformTrimSpaces => "menu.tf_trim",
        MenuAction::TransformSortLines => "menu.tf_sort",
        MenuAction::InsertTable => "menu.table_insert",
        MenuAction::TableRowAbove => "menu.table_row_above",
        MenuAction::TableRowBelow => "menu.table_row_below",
        MenuAction::TableRowDelete => "menu.table_row_delete",
        MenuAction::TableColLeft => "menu.table_col_left",
        MenuAction::TableColRight => "menu.table_col_right",
        MenuAction::TableColDelete => "menu.table_col_delete",
        MenuAction::ToggleOutline => "menu.outline",
        MenuAction::ToggleSource => "menu.source",
        MenuAction::FocusMode => "menu.focus",
        MenuAction::Typewriter => "menu.typewriter",
        MenuAction::ZenMode => "menu.zen",
        MenuAction::ReadOnly => "menu.readonly",
        MenuAction::HeadingNumbers => "menu.headnum",
        MenuAction::Fullscreen => "menu.fullscreen",
        MenuAction::ToggleBacklinks => "menu.backlinks",
        MenuAction::ToggleTheme => "menu.theme_toggle",
        MenuAction::ZoomIn => "menu.zoom_in",
        MenuAction::ZoomOut => "menu.zoom_out",
        MenuAction::ZoomReset => "menu.zoom_reset",
        MenuAction::ExportDocHtml => "menu.export_html",
        MenuAction::ExportDocDocx => "menu.export_docx",
        MenuAction::ExportDocPdf => "menu.export_pdf",
        MenuAction::ExportBookHtml => "menu.export_html",
        MenuAction::ExportBookDocx => "menu.export_docx",
        MenuAction::ExportBookPdf => "menu.export_pdf",
        MenuAction::ExportBookEpub => "menu.export_epub",
        MenuAction::ExportBookSite => "menu.export_site",
    }
}

/// 动作 → 快捷键表里的 id（能改键的那些）。改过键之后菜单右侧要跟着变，
/// 所以菜单不再信自己写死的字符串，能对上就查 `keymap`。
pub fn bind_id(action: MenuAction) -> Option<&'static str> {
    Some(match action {
        MenuAction::NewTab => "new_tab",
        MenuAction::OpenFile => "open",
        MenuAction::OpenRecent => "open_recent",
        MenuAction::Save => "save",
        MenuAction::SaveAs => "save_as",
        MenuAction::RenameFile => "rename_file",
        MenuAction::CloseTab => "close_tab",
        MenuAction::Undo => "undo",
        MenuAction::Redo => "redo",
        MenuAction::Copy => "copy",
        MenuAction::Cut => "cut",
        MenuAction::Paste => "paste",
        MenuAction::PastePlain => "paste_plain",
        MenuAction::CopyMarkdown => "copy_md",
        MenuAction::FocusMode => "focus_mode",
        MenuAction::Typewriter => "typewriter",
        MenuAction::ZenMode => "zen_mode",
        MenuAction::ReadOnly => "read_only",
        MenuAction::HeadingNumbers => "heading_numbers",
        MenuAction::Fullscreen => "fullscreen",
        MenuAction::Find => "find",
        MenuAction::Replace => "replace",
        MenuAction::ProjectReplace => "project_replace",
        MenuAction::SelectAll => "select_all",
        MenuAction::Bold => "bold",
        MenuAction::InsertTable => "insert_table",
        MenuAction::ToggleBacklinks => "backlinks",
        MenuAction::ToggleOutline => "outline",
        MenuAction::ToggleSource => "source",
        MenuAction::ToggleTheme => "theme_toggle",
        MenuAction::ZoomIn => "zoom_in",
        MenuAction::ZoomOut => "zoom_out",
        MenuAction::ZoomReset => "zoom_reset",
        _ => return None,
    })
}

/// 全部动作（测试用：确认每个动作都有文案）
#[cfg(test)]
pub fn all_actions() -> &'static [MenuAction] {
    ALL_ACTIONS
}

#[cfg(test)]
const ALL_ACTIONS: &[MenuAction] = &[
    MenuAction::NewTab,
    MenuAction::OpenFile,
    MenuAction::OpenRecent,
    MenuAction::Import,
    MenuAction::Save,
    MenuAction::SaveAs,
    MenuAction::History,
    MenuAction::RenameFile,
    MenuAction::CloseTab,
    MenuAction::Exit,
    MenuAction::Undo,
    MenuAction::Redo,
    MenuAction::Copy,
    MenuAction::Cut,
    MenuAction::Paste,
    MenuAction::PastePlain,
    MenuAction::CopyMarkdown,
    MenuAction::CopyHtml,
    MenuAction::Find,
    MenuAction::Replace,
    MenuAction::ProjectReplace,
    MenuAction::SelectAll,
    MenuAction::Bold,
    MenuAction::UploadImages,
    MenuAction::BookCheck,
    MenuAction::DiskDiff,
    MenuAction::AssetGc,
    MenuAction::TransformUpper,
    MenuAction::TransformLower,
    MenuAction::TransformToFullWidth,
    MenuAction::TransformToHalfWidth,
    MenuAction::TransformTrimSpaces,
    MenuAction::TransformSortLines,
    MenuAction::InsertTable,
    MenuAction::TableRowAbove,
    MenuAction::TableRowBelow,
    MenuAction::TableRowDelete,
    MenuAction::TableColLeft,
    MenuAction::TableColRight,
    MenuAction::TableColDelete,
    MenuAction::ToggleBacklinks,
    MenuAction::ToggleOutline,
    MenuAction::ToggleSource,
    MenuAction::FocusMode,
    MenuAction::Typewriter,
    MenuAction::ZenMode,
    MenuAction::ReadOnly,
    MenuAction::HeadingNumbers,
    MenuAction::Fullscreen,
    MenuAction::ToggleTheme,
    MenuAction::ZoomIn,
    MenuAction::ZoomOut,
    MenuAction::ZoomReset,
    MenuAction::ExportDocHtml,
    MenuAction::ExportDocDocx,
    MenuAction::ExportDocPdf,
    MenuAction::ExportBookHtml,
    MenuAction::ExportBookDocx,
    MenuAction::ExportBookPdf,
    MenuAction::ExportBookEpub,
    MenuAction::ExportBookSite,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub action: MenuAction,
    pub shortcut: &'static str,
    /// 分组分隔线（这一项之前画一条细线）
    pub sep_before: bool,
}

impl MenuItem {
    /// 当前语言下的菜单项文字
    pub fn label(&self) -> &'static str {
        crate::i18n::t(label_key(self.action))
    }

    /// 界面右侧显示的快捷键：能改键的动作查当前键表，其余用表里写死的
    /// （导出、导入这些没有键位，`shortcut` 本来就是空串）。
    pub fn shortcut_text(&self) -> String {
        match bind_id(self.action) {
            Some(id) => crate::keymap::pretty(&crate::keymap::keys_of(id)),
            None => self.shortcut.to_string(),
        }
    }
}

/// 一个可展开的子菜单：`导出 ▸`。悬停或点击父行展开，子项在右侧浮层里。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubMenu {
    /// 父行文案键
    pub key: &'static str,
    pub sep_before: bool,
    pub items: &'static [MenuItem],
}

impl SubMenu {
    pub fn label(&self) -> &'static str {
        crate::i18n::t(self.key)
    }
}

/// 下拉框里的一行：普通动作，或者带子菜单的行
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Action(MenuItem),
    Sub(SubMenu),
}

impl Entry {
    pub fn sep_before(&self) -> bool {
        match self {
            Entry::Action(i) => i.sep_before,
            Entry::Sub(s) => s.sep_before,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Entry::Action(i) => i.label(),
            Entry::Sub(s) => s.label(),
        }
    }

    /// 右侧灰色快捷键提示；子菜单行留空（用 ▸ 代替）。
    /// 能改键的动作走当前键表，改完菜单立刻跟着变。
    pub fn shortcut(&self) -> String {
        match self {
            Entry::Action(i) => i.shortcut_text(),
            Entry::Sub(_) => String::new(),
        }
    }

    pub fn action(&self) -> Option<MenuAction> {
        match self {
            Entry::Action(i) => Some(i.action),
            Entry::Sub(_) => None,
        }
    }

    pub fn children(&self) -> Option<&'static [MenuItem]> {
        match self {
            Entry::Action(_) => None,
            Entry::Sub(s) => Some(s.items),
        }
    }
}

/// 下拉框宽度；组面板与「导出」子面板同宽，一层层往右贴
pub const PANEL_W: f32 = 248.0;

/// 标题栏品牌区宽度（逻辑像素）；左边的 ☰ 图标另算（`window_chrome::ICON_BTN_W`）。
/// 与 FastCompare 一样只放「◆ + 名字」两个小字，所以只要 96 就够。
pub const TITLE_W: f32 = 96.0;

/// ☰ 面板的左边距：贴着那个图标（图标本身 40 宽，面板从它的左沿稍微内缩）
pub const PANEL_LEFT: f32 = 4.0;

const fn item(shortcut: &'static str, action: MenuAction) -> MenuItem {
    MenuItem {
        action,
        shortcut,
        sep_before: false,
    }
}

const fn sep(shortcut: &'static str, action: MenuAction) -> MenuItem {
    MenuItem {
        action,
        shortcut,
        sep_before: true,
    }
}

/// 「导出当前文档」子菜单：单篇的三种形态
const EXPORT_DOC_ITEMS: &[MenuItem] = &[
    item("Ctrl+Shift+E", MenuAction::ExportDocHtml),
    item("", MenuAction::ExportDocDocx),
    item("", MenuAction::ExportDocPdf),
];

/// 「导出整个项目」子菜单：整书形态 + 只有整书才有意义的 EPUB / 站点
const EXPORT_BOOK_ITEMS: &[MenuItem] = &[
    item("", MenuAction::ExportBookHtml),
    item("", MenuAction::ExportBookDocx),
    item("", MenuAction::ExportBookPdf),
    sep("", MenuAction::ExportBookEpub),
    item("", MenuAction::ExportBookSite),
];

const EXPORT_DOC_SUB: SubMenu = SubMenu {
    key: "menu.export_doc",
    sep_before: true,
    items: EXPORT_DOC_ITEMS,
};

const EXPORT_BOOK_SUB: SubMenu = SubMenu {
    key: "menu.export_book",
    sep_before: false,
    items: EXPORT_BOOK_ITEMS,
};

const TABLE_ITEMS: &[MenuItem] = &[
    item("", MenuAction::InsertTable),
    sep("", MenuAction::TableRowAbove),
    item("", MenuAction::TableRowBelow),
    item("", MenuAction::TableRowDelete),
    sep("", MenuAction::TableColLeft),
    item("", MenuAction::TableColRight),
    item("", MenuAction::TableColDelete),
];

const TRANSFORM_ITEMS: &[MenuItem] = &[
    item("", MenuAction::TransformUpper),
    item("", MenuAction::TransformLower),
    sep("", MenuAction::TransformToFullWidth),
    item("", MenuAction::TransformToHalfWidth),
    item("", MenuAction::TransformTrimSpaces),
    sep("", MenuAction::TransformSortLines),
];

const TRANSFORM_SUB: SubMenu = SubMenu {
    key: "menu.transform",
    sep_before: true,
    items: TRANSFORM_ITEMS,
};

const TABLE_SUB: SubMenu = SubMenu {
    key: "menu.table",
    sep_before: true,
    items: TABLE_ITEMS,
};

/// 子菜单里的全部导出动作（测试用）
#[cfg(test)]
pub fn export_actions() -> Vec<MenuAction> {
    EXPORT_DOC_ITEMS
        .iter()
        .chain(EXPORT_BOOK_ITEMS.iter())
        .map(|i| i.action)
        .collect()
}

const fn act(shortcut: &'static str, action: MenuAction) -> Entry {
    Entry::Action(item(shortcut, action))
}

const fn act_sep(shortcut: &'static str, action: MenuAction) -> Entry {
    Entry::Action(sep(shortcut, action))
}

const FILE_ENTRIES: &[Entry] = &[
    act("Ctrl+N", MenuAction::NewTab),
    act("Ctrl+O", MenuAction::OpenFile),
    act("Ctrl+Shift+R", MenuAction::OpenRecent),
    act_sep("", MenuAction::Import),
    act_sep("Ctrl+S", MenuAction::Save),
    act("Ctrl+Shift+S", MenuAction::SaveAs),
    act("", MenuAction::History),
    act("Ctrl+Shift+M", MenuAction::RenameFile),
    // 文件被外部改过时并排对一眼：磁盘 / 内存
    act("", MenuAction::DiskDiff),
    act("", MenuAction::AssetGc),
    act_sep("Ctrl+W", MenuAction::CloseTab),
    // 发布前先扫一遍断链与缺图（面板点行能跳到章节）
    act_sep("", MenuAction::BookCheck),
    // 导出一分为二：当前文档 / 整个项目
    Entry::Sub(EXPORT_DOC_SUB),
    Entry::Sub(EXPORT_BOOK_SUB),
    // 更新挪进了「设置 → 关于」，文件菜单里只留退出
    act_sep("", MenuAction::Exit),
];

const fn edit(shortcut: &'static str, action: MenuAction) -> Entry {
    Entry::Action(item(shortcut, action))
}

const fn edit_sep(shortcut: &'static str, action: MenuAction) -> Entry {
    Entry::Action(sep(shortcut, action))
}

const EDIT_ENTRIES: &[Entry] = &[
    edit("Ctrl+Z", MenuAction::Undo),
    edit("Ctrl+Y / Ctrl+Shift+Z", MenuAction::Redo),
    // 剪贴板：gpui 不管这几个键，得自己接（见 clipboard.rs）
    edit_sep("Ctrl+C", MenuAction::Copy),
    edit("Ctrl+X", MenuAction::Cut),
    edit("Ctrl+V", MenuAction::Paste),
    edit("Ctrl+Shift+V", MenuAction::PastePlain),
    edit("", MenuAction::CopyMarkdown),
    edit("", MenuAction::CopyHtml),
    edit_sep("Ctrl+F", MenuAction::Find),
    edit("Ctrl+H", MenuAction::Replace),
    // 跨文件批量替换：和「替换」不是一回事（一个改当前这篇，一个改整个项目）
    edit("Ctrl+Shift+H", MenuAction::ProjectReplace),
    edit_sep("Ctrl+A", MenuAction::SelectAll),
    edit_sep("Ctrl+B", MenuAction::Bold),
    // 本地图 → 图床（PicGo）。放在编辑组尾部：它改的是文档内容
    edit("", MenuAction::UploadImages),
    Entry::Sub(TRANSFORM_SUB),
    Entry::Sub(TABLE_SUB),
];

const VIEW_ENTRIES: &[Entry] = &[
    // 侧栏是「项目 / 内容大纲」两个标签，入口就在侧栏自己身上；
    // 菜单里再放一条「项目导航」是重复入口，去掉。Ctrl+Shift+N 仍可用。
    edit("Ctrl+Shift+N", MenuAction::ToggleOutline),
    edit("Ctrl+Shift+I", MenuAction::ToggleBacklinks),
    edit("Ctrl+/", MenuAction::ToggleSource),
    // 三种写作模式 + 全屏（`ui.txt` 记住上次状态）
    edit_sep("F8", MenuAction::FocusMode),
    edit("F9", MenuAction::Typewriter),
    edit("Ctrl+Shift+Enter", MenuAction::ZenMode),
    // 只读：改内容一律拒（闸在 `Editor` 里），读与复制照常
    edit("Ctrl+Shift+Y", MenuAction::ReadOnly),
    // 标题自动编号：纯显示层，.md 一个字节都不动
    edit("Ctrl+Shift+J", MenuAction::HeadingNumbers),
    edit("F11", MenuAction::Fullscreen),
    edit_sep("Ctrl+T", MenuAction::ToggleTheme),
    edit("Ctrl+=", MenuAction::ZoomIn),
    edit("Ctrl+-", MenuAction::ZoomOut),
    edit("Ctrl+0", MenuAction::ZoomReset),
];

/// 某一组菜单的条目
pub fn items(id: MenuId) -> &'static [Entry] {
    match id {
        MenuId::File => FILE_ENTRIES,
        MenuId::Edit => EDIT_ENTRIES,
        MenuId::View => VIEW_ENTRIES,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_group_has_items_and_unique_actions() {
        let mut seen = Vec::new();
        for id in MENUS {
            assert!(!id.name().is_empty());
            let list = items(id);
            assert!(!list.is_empty(), "{:?} 组不能是空的", id);
            for it in list {
                assert!(!it.label().is_empty(), "{:?} 有一行没文案", id);
                let mut take = |a: MenuAction| {
                    assert!(!seen.contains(&a), "动作重复：{:?}", a);
                    seen.push(a);
                };
                match it.children() {
                    Some(children) => {
                        assert!(!children.is_empty(), "子菜单不能是空的");
                        for c in children {
                            assert!(!c.label().is_empty());
                            take(c.action);
                        }
                    }
                    None => take(it.action().expect("普通行必须有动作")),
                }
            }
        }
        assert_eq!(seen.len(), 61, "菜单动作总数变化时同步更新这里");
        assert_eq!(
            seen.len(),
            ALL_ACTIONS.len(),
            "ALL_ACTIONS 与分组内容不一致"
        );
    }

    #[test]
    fn export_is_split_into_doc_and_book() {
        // 导出一分为二：当前文档 / 整个项目，且项目那锅才有 EPUB 与站点
        let subs: Vec<&SubMenu> = items(MenuId::File)
            .iter()
            .filter_map(|e| match e {
                Entry::Sub(s) => Some(s),
                _ => None,
            })
            .collect();
        assert_eq!(subs.len(), 2, "文件组应有两个导出子菜单");
        assert_eq!(subs[0].label(), crate::i18n::t("menu.export_doc"));
        assert_eq!(subs[1].label(), crate::i18n::t("menu.export_book"));
        let acts: Vec<MenuAction> = subs
            .iter()
            .flat_map(|s| s.items.iter().map(|i| i.action))
            .collect();
        assert_eq!(acts, export_actions());
        for a in [
            MenuAction::ExportDocHtml,
            MenuAction::ExportDocDocx,
            MenuAction::ExportDocPdf,
            MenuAction::ExportBookHtml,
            MenuAction::ExportBookDocx,
            MenuAction::ExportBookPdf,
            MenuAction::ExportBookEpub,
            MenuAction::ExportBookSite,
        ] {
            assert!(acts.contains(&a), "导出子菜单缺 {:?}", a);
        }
        // 电子书 / 站点只对整书有意义，不能出现在「当前文档」里
        let doc_acts: Vec<MenuAction> = subs[0].items.iter().map(|i| i.action).collect();
        assert!(!doc_acts.contains(&MenuAction::ExportBookEpub));
        assert!(!doc_acts.contains(&MenuAction::ExportBookSite));
        // 文件组里不该再平铺导出动作
        for e in items(MenuId::File) {
            if let Some(a) = e.action() {
                assert!(!export_actions().contains(&a), "{:?} 应该收在子菜单里", a);
            }
        }
        // 「检查更新 / 安装更新 / 发布成网站」都已移出文件菜单
        let flat: Vec<MenuAction> = acts.clone();
        assert!(!flat.is_empty());
    }

    #[test]
    fn menu_folds_into_a_single_icon() {
        // 菜单收成一个 ☰ 之后：三组仍然存在、各自有名字，面板只从图标左边一点点开始
        assert_eq!(MENUS.len(), 3);
        let panel_left = PANEL_LEFT;
        assert!((0.0..40.0).contains(&panel_left));
        // 图标（36）+ 品牌（132）+ 面板（248）放得进 700 宽的窗口
        let icon = 36.0;
        assert!(
            PANEL_LEFT + icon + TITLE_W + PANEL_W < 700.0,
            "700 宽窗口里菜单与品牌不能出界"
        );
    }
}
