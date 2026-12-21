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
    RenameFile,
    CloseTab,
    CheckUpdate,
    InstallUpdate,
    Exit,
    // 编辑
    Undo,
    Redo,
    Find,
    Replace,
    SelectAll,
    Bold,
    UploadImages,
    // 视图
    ToggleNav,
    ToggleBacklinks,
    ToggleOutline,
    ToggleSource,
    ToggleTheme,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    About,
    // 导出
    ExportPanel,
    ExportHtml,
    ExportDocx,
    ExportPdf,
    ExportEpub,
    ExportSite,
    PublishSite,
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
        MenuAction::RenameFile => "menu.rename",
        MenuAction::CloseTab => "menu.close_tab",
        MenuAction::CheckUpdate => "menu.check_update",
        MenuAction::InstallUpdate => "menu.install_update",
        MenuAction::Exit => "menu.exit",
        MenuAction::Undo => "menu.undo",
        MenuAction::Redo => "menu.redo",
        MenuAction::Find => "menu.find",
        MenuAction::Replace => "menu.replace",
        MenuAction::SelectAll => "menu.select_all",
        MenuAction::Bold => "menu.bold",
        MenuAction::UploadImages => "menu.upload_images",
        MenuAction::ToggleNav => "menu.nav",
        MenuAction::ToggleOutline => "menu.outline",
        MenuAction::ToggleSource => "menu.source",
        MenuAction::ToggleBacklinks => "menu.backlinks",
        MenuAction::ToggleTheme => "menu.theme_toggle",
        MenuAction::ZoomIn => "menu.zoom_in",
        MenuAction::ZoomOut => "menu.zoom_out",
        MenuAction::ZoomReset => "menu.zoom_reset",
        MenuAction::About => "menu.about",
        MenuAction::ExportPanel => "menu.export_panel",
        MenuAction::ExportHtml => "menu.export_html",
        MenuAction::ExportDocx => "menu.export_docx",
        MenuAction::ExportPdf => "menu.export_pdf",
        MenuAction::ExportEpub => "menu.export_epub",
        MenuAction::ExportSite => "menu.export_site",
        MenuAction::PublishSite => "menu.publish_site",
    }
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
    MenuAction::RenameFile,
    MenuAction::CloseTab,
    MenuAction::CheckUpdate,
    MenuAction::InstallUpdate,
    MenuAction::Exit,
    MenuAction::Undo,
    MenuAction::Redo,
    MenuAction::Find,
    MenuAction::Replace,
    MenuAction::SelectAll,
    MenuAction::Bold,
    MenuAction::UploadImages,
    MenuAction::ToggleNav,
    MenuAction::ToggleBacklinks,
    MenuAction::ToggleOutline,
    MenuAction::ToggleSource,
    MenuAction::ToggleTheme,
    MenuAction::ZoomIn,
    MenuAction::ZoomOut,
    MenuAction::ZoomReset,
    MenuAction::About,
    MenuAction::ExportPanel,
    MenuAction::ExportHtml,
    MenuAction::ExportDocx,
    MenuAction::ExportPdf,
    MenuAction::ExportEpub,
    MenuAction::ExportSite,
    MenuAction::PublishSite,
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

    /// 右侧灰色快捷键提示；子菜单行留空（用 ▸ 代替）
    pub fn shortcut(&self) -> &'static str {
        match self {
            Entry::Action(i) => i.shortcut,
            Entry::Sub(_) => "",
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

/// 「导出」子菜单的内容：各个导出目标 + 发布站点
const EXPORT_ITEMS: &[MenuItem] = &[
    sep("Ctrl+Shift+B", MenuAction::ExportPanel),
    item("Ctrl+Shift+E", MenuAction::ExportHtml),
    item("", MenuAction::ExportDocx),
    item("", MenuAction::ExportPdf),
    item("", MenuAction::ExportEpub),
    item("", MenuAction::ExportSite),
    sep("", MenuAction::PublishSite),
];

const EXPORT_SUB: SubMenu = SubMenu {
    key: "menu.export",
    sep_before: true,
    items: EXPORT_ITEMS,
};

/// 子菜单里的全部导出动作（测试用）
#[cfg(test)]
pub fn export_actions() -> Vec<MenuAction> {
    EXPORT_ITEMS.iter().map(|i| i.action).collect()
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
    act("Ctrl+Shift+M", MenuAction::RenameFile),
    act_sep("Ctrl+W", MenuAction::CloseTab),
    // 导出收进子菜单：文件组里只留一行「导出 ▸」
    Entry::Sub(EXPORT_SUB),
    // 更新与退出留在最下面
    act_sep("", MenuAction::CheckUpdate),
    act("", MenuAction::InstallUpdate),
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
    edit("Ctrl+Shift+Z", MenuAction::Redo),
    edit_sep("Ctrl+F", MenuAction::Find),
    edit("Ctrl+H", MenuAction::Replace),
    edit_sep("Ctrl+A", MenuAction::SelectAll),
    edit_sep("Ctrl+B", MenuAction::Bold),
    // 本地图 → 图床（PicGo）。放在编辑组尾部：它改的是文档内容
    edit("", MenuAction::UploadImages),
];

const VIEW_ENTRIES: &[Entry] = &[
    edit("Ctrl+Shift+N", MenuAction::ToggleNav),
    edit("Ctrl+Shift+O", MenuAction::ToggleOutline),
    edit("Ctrl+Shift+I", MenuAction::ToggleBacklinks),
    edit("Ctrl+/", MenuAction::ToggleSource),
    edit_sep("Ctrl+T", MenuAction::ToggleTheme),
    edit("Ctrl+=", MenuAction::ZoomIn),
    edit("Ctrl+-", MenuAction::ZoomOut),
    edit("Ctrl+0", MenuAction::ZoomReset),
    edit_sep("", MenuAction::About),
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
        assert_eq!(seen.len(), 34, "菜单动作总数变化时同步更新这里");
        assert_eq!(
            seen.len(),
            ALL_ACTIONS.len(),
            "ALL_ACTIONS 与分组内容不一致"
        );
    }

    #[test]
    fn export_is_a_submenu_of_file_group() {
        let subs: Vec<&SubMenu> = items(MenuId::File)
            .iter()
            .filter_map(|e| match e {
                Entry::Sub(s) => Some(s),
                _ => None,
            })
            .collect();
        assert_eq!(subs.len(), 1, "文件组只应有一个子菜单");
        assert_eq!(subs[0].label(), crate::i18n::t("menu.export"));
        let acts: Vec<MenuAction> = subs[0].items.iter().map(|i| i.action).collect();
        assert_eq!(acts, export_actions());
        for a in [
            MenuAction::ExportPanel,
            MenuAction::ExportHtml,
            MenuAction::ExportDocx,
            MenuAction::ExportPdf,
            MenuAction::ExportEpub,
            MenuAction::ExportSite,
            MenuAction::PublishSite,
        ] {
            assert!(acts.contains(&a), "「导出」子菜单缺 {:?}", a);
        }
        // 文件组里不该再平铺导出动作
        for e in items(MenuId::File) {
            if let Some(a) = e.action() {
                assert!(!export_actions().contains(&a), "{:?} 应该收在子菜单里", a);
            }
        }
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
