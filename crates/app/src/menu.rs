//! 顶部菜单栏的数据：四组下拉（文件 / 编辑 / 视图 / 导出）。
//!
//! 为什么不把菜单项写死在渲染代码里：菜单是可枚举的产品功能表，独立成数据后
//! 可以单测「导出组包含全部目标」「每组都有条目」，加功能只改这一处。
//! 点击后的实际动作由 `main.rs` 的 `run_menu_action` 分派到已有的方法上——
//! 不复制编辑逻辑，只多一个入口。

/// 菜单栏四组下拉
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuId {
    File,
    Edit,
    View,
    Export,
}

/// 菜单栏从左到右的顺序与显示名
pub const MENUS: [(MenuId, &str); 4] = [
    (MenuId::File, "文件"),
    (MenuId::Edit, "编辑"),
    (MenuId::View, "视图"),
    (MenuId::Export, "导出"),
];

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
    Exit,
    // 编辑
    Undo,
    Redo,
    Find,
    Replace,
    SelectAll,
    Bold,
    // 视图
    ToggleNav,
    ToggleBacklinks,
    ToggleOutline,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: &'static str,
    pub shortcut: &'static str,
    pub action: MenuAction,
    /// 分组分隔线（这一项之前画一条细线）
    pub sep_before: bool,
}

const fn item(label: &'static str, shortcut: &'static str, action: MenuAction) -> MenuItem {
    MenuItem {
        label,
        shortcut,
        action,
        sep_before: false,
    }
}

const fn sep(label: &'static str, shortcut: &'static str, action: MenuAction) -> MenuItem {
    MenuItem {
        label,
        shortcut,
        action,
        sep_before: true,
    }
}

const FILE_ITEMS: &[MenuItem] = &[
    item("新建标签", "Ctrl+N", MenuAction::NewTab),
    item("打开…", "Ctrl+O", MenuAction::OpenFile),
    item("打开最近", "Ctrl+Shift+R", MenuAction::OpenRecent),
    sep("导入 Word / PDF / HTML…", "", MenuAction::Import),
    sep("保存", "Ctrl+S", MenuAction::Save),
    item("另存为…", "Ctrl+Shift+S", MenuAction::SaveAs),
    item("重命名…", "Ctrl+Shift+M", MenuAction::RenameFile),
    sep("关闭标签", "Ctrl+W", MenuAction::CloseTab),
    sep("退出", "", MenuAction::Exit),
];

const EDIT_ITEMS: &[MenuItem] = &[
    item("撤销", "Ctrl+Z", MenuAction::Undo),
    item("重做", "Ctrl+Shift+Z", MenuAction::Redo),
    sep("查找", "Ctrl+F", MenuAction::Find),
    item("查找替换", "Ctrl+H", MenuAction::Replace),
    sep("全选", "Ctrl+A", MenuAction::SelectAll),
    sep("加粗", "Ctrl+B", MenuAction::Bold),
];

const VIEW_ITEMS: &[MenuItem] = &[
    item("项目导航", "Ctrl+Shift+N", MenuAction::ToggleNav),
    item("篇内大纲", "Ctrl+Shift+O", MenuAction::ToggleOutline),
    item("反向链接", "Ctrl+Shift+I", MenuAction::ToggleBacklinks),
    sep("主题明暗", "Ctrl+T", MenuAction::ToggleTheme),
    item("增大字号", "Ctrl+=", MenuAction::ZoomIn),
    item("减小字号", "Ctrl+-", MenuAction::ZoomOut),
    item("重置字号", "Ctrl+0", MenuAction::ZoomReset),
    sep("关于 MarkDocs", "", MenuAction::About),
];

const EXPORT_ITEMS: &[MenuItem] = &[
    item("导出…", "Ctrl+Shift+B", MenuAction::ExportPanel),
    sep("HTML", "Ctrl+Shift+E", MenuAction::ExportHtml),
    item("Word（.docx）", "", MenuAction::ExportDocx),
    item("PDF（打印页）", "", MenuAction::ExportPdf),
    item("EPUB 电子书", "", MenuAction::ExportEpub),
    item("静态网站", "", MenuAction::ExportSite),
    sep("发布成网站…", "", MenuAction::PublishSite),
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
        for (id, label) in MENUS {
            assert!(!label.is_empty());
            let list = items(id);
            assert!(!list.is_empty(), "{label} 组不能是空的");
            for it in list {
                assert!(!it.label.is_empty());
                assert!(!seen.contains(&it.action), "动作重复：{:?}", it.action);
                seen.push(it.action);
            }
        }
        assert_eq!(seen.len(), 30, "菜单动作总数变化时同步更新这里");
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
