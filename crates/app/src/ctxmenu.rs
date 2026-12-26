//! 正文右键菜单：只列光标这块真能用的动作。
//!
//! 表格里给行列增删，其他块给段落 / 标题 / 插入表格，剪贴三项常驻。

use markdocs_core::model::BlockKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CtxAction {
    Paragraph,
    NewParagraph,
    Heading(u8),
    InsertTable,
    TableRowAbove,
    TableRowBelow,
    TableRowDelete,
    TableColLeft,
    TableColRight,
    TableColDelete,
    Cut,
    Copy,
    Paste,
}

pub(crate) struct CtxItem {
    pub key: &'static str,
    pub action: CtxAction,
    pub sep_before: bool,
}

pub(crate) struct CtxMenu {
    pub x: f32,
    pub y: f32,
    pub items: Vec<CtxItem>,
}

impl CtxMenu {
    pub fn new(x: f32, y: f32, kind: BlockKind) -> Self {
        let mut items = Vec::new();
        let mut push = |key, action, sep_before| {
            items.push(CtxItem {
                key,
                action,
                sep_before,
            })
        };
        if kind == BlockKind::Table {
            push("menu.table_row_above", CtxAction::TableRowAbove, false);
            push("menu.table_row_below", CtxAction::TableRowBelow, false);
            push("menu.table_row_delete", CtxAction::TableRowDelete, false);
            push("menu.table_col_left", CtxAction::TableColLeft, true);
            push("menu.table_col_right", CtxAction::TableColRight, false);
            push("menu.table_col_delete", CtxAction::TableColDelete, false);
        } else {
            push("menu.new_paragraph", CtxAction::NewParagraph, false);
            push("menu.paragraph", CtxAction::Paragraph, false);
            push("menu.h1", CtxAction::Heading(1), false);
            push("menu.h2", CtxAction::Heading(2), false);
            push("menu.h3", CtxAction::Heading(3), false);
            push("menu.table_insert", CtxAction::InsertTable, true);
        }
        push("menu.cut", CtxAction::Cut, true);
        push("menu.copy", CtxAction::Copy, false);
        push("menu.paste", CtxAction::Paste, false);
        Self { x, y, items }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(menu: &CtxMenu) -> Vec<CtxAction> {
        menu.items.iter().map(|i| i.action).collect()
    }

    #[test]
    fn table_blocks_get_row_and_column_ops() {
        let a = actions(&CtxMenu::new(0.0, 0.0, BlockKind::Table));
        assert!(a.contains(&CtxAction::TableRowAbove));
        assert!(a.contains(&CtxAction::TableColDelete));
        assert!(!a.contains(&CtxAction::Heading(1)));
    }

    #[test]
    fn plain_blocks_get_paragraph_and_table_insert() {
        let a = actions(&CtxMenu::new(0.0, 0.0, BlockKind::Paragraph));
        assert_eq!(
            &a[..4],
            &[
                CtxAction::NewParagraph,
                CtxAction::Paragraph,
                CtxAction::Heading(1),
                CtxAction::Heading(2)
            ]
        );
        assert!(a.contains(&CtxAction::InsertTable));
        assert!(!a.contains(&CtxAction::TableRowDelete));
    }
}
