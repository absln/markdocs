//! 顶部菜单栏的数据：四组下拉（文件 / 编辑 / 视图 / 导出）。
//!
//! 为什么不把菜单项写死在渲染代码里：菜单是可枚举的产品功能表，独立成数据后
//! 可以单测「导出组包含全部目标」「每组都有条目」，加功能只改这一处。
//! 点击后的实际动作由 `main.rs` 的 `run_menu_action` 分派到已有的方法上——
//! 不复制编辑逻辑，只多一个入口。
//!
//! 显示文案不写在这里，只写文案键（`menu.save` 之类）：键到文字的映射在
//! `i18n`，菜单渲染时现查，切语言不用重建任何数据结构。

/// 菜单栏四组下拉
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuId {
    File,
    Edit,
    View,
    Export,
}

/// 菜单栏从左到右的顺序
pub const MENUS: [MenuId; 4] = [MenuId::File, MenuId::Edit, MenuId::View, MenuId::Export];

impl MenuId {
    /// 组名文案键 → `i18n::t()`
    pub fn key(self) -> &'static str {
        match self {
            MenuId::File => "menu.file",
            MenuId::Edit => "menu.edit",
            MenuId::View => "menu.view",
            MenuId::Export => "menu.export",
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

const FILE_ITEMS: &[MenuItem] = &[
    item("Ctrl+N", MenuAction::NewTab),
    item("Ctrl+O", MenuAction::OpenFile),
    item("Ctrl+Shift+R", MenuAction::OpenRecent),
    sep("", MenuAction::Import),
    sep("Ctrl+S", MenuAction::Save),
    item("Ctrl+Shift+S", MenuAction::SaveAs),
    item("Ctrl+Shift+M", MenuAction::RenameFile),
    sep("Ctrl+W", MenuAction::CloseTab),
    sep("", MenuAction::CheckUpdate),
    item("", MenuAction::InstallUpdate),
    sep("", MenuAction::Exit),
];

const EDIT_ITEMS: &[MenuItem] = &[
    item("Ctrl+Z", MenuAction::Undo),
    item("Ctrl+Shift+Z", MenuAction::Redo),
    sep("Ctrl+F", MenuAction::Find),
    item("Ctrl+H", MenuAction::Replace),
    sep("Ctrl+A", MenuAction::SelectAll),
    sep("Ctrl+B", MenuAction::Bold),
    // 本地图 → 图床（PicGo）。放在编辑组尾部：它改的是文档内容
    item("", MenuAction::UploadImages),
];

const VIEW_ITEMS: &[MenuItem] = &[
    item("Ctrl+Shift+N", MenuAction::ToggleNav),
    item("Ctrl+Shift+O", MenuAction::ToggleOutline),
    item("Ctrl+Shift+I", MenuAction::ToggleBacklinks),
    item("Ctrl+/", MenuAction::ToggleSource),
    sep("Ctrl+T", MenuAction::ToggleTheme),
    item("Ctrl+=", MenuAction::ZoomIn),
    item("Ctrl+-", MenuAction::ZoomOut),
    item("Ctrl+0", MenuAction::ZoomReset),
    sep("", MenuAction::About),
];

const EXPORT_ITEMS: &[MenuItem] = &[
    item("Ctrl+Shift+B", MenuAction::ExportPanel),
    sep("Ctrl+Shift+E", MenuAction::ExportHtml),
    item("", MenuAction::ExportDocx),
    item("", MenuAction::ExportPdf),
    item("", MenuAction::ExportEpub),
    item("", MenuAction::ExportSite),
    sep("", MenuAction::PublishSite),
];

/// 某一组菜单的条目
pub fn items(id: MenuId) -> &'static [MenuItem] {
    match id {
        MenuId::File => FILE_ITEMS,
        MenuId::Edit => EDIT_ITEMS,
        MenuId::View => VIEW_ITEMS,
        MenuId::Export => EXPORT_ITEMS,
    }
}

/// 菜单按钮宽度与标题区宽度（逻辑像素）；下拉框的左偏移按它计算。
pub const TITLE_W: f32 = 132.0;
pub const BUTTON_W: f32 = 52.0;

/// 第 `idx` 组下拉框的左边距：对齐它的菜单按钮。
pub fn dropdown_left(idx: usize) -> f32 {
    TITLE_W + idx as f32 * BUTTON_W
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
                assert!(!it.label().is_empty());
                assert!(!seen.contains(&it.action), "动作重复：{:?}", it.action);
                seen.push(it.action);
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
    fn export_group_covers_all_targets() {
        let acts: Vec<MenuAction> = items(MenuId::Export).iter().map(|i| i.action).collect();
        for a in [
            MenuAction::ExportPanel,
            MenuAction::ExportHtml,
            MenuAction::ExportDocx,
            MenuAction::ExportPdf,
            MenuAction::ExportEpub,
            MenuAction::ExportSite,
            MenuAction::PublishSite,
        ] {
            assert!(acts.contains(&a), "导出组缺 {:?}", a);
        }
    }

    #[test]
    fn dropdown_offsets_align_with_buttons() {
        assert_eq!(dropdown_left(0), TITLE_W);
        assert_eq!(dropdown_left(1), TITLE_W + BUTTON_W);
        assert!(
            dropdown_left(3) + 240.0 < 700.0,
            "700 宽窗口里下拉框不能出界"
        );
    }
}
