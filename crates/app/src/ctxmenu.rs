//! 正文右键菜单：照 Typora 的分组——剪贴、行内格式、块格式、段落、插入。
//!
//! 表格块换成行列增删，块格式与段落对它没意义，只留剪贴与插入。

use markdocs_core::model::BlockKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CtxAction {
    Cut,
    Copy,
    Paste,
    CopyAsMarkdown,
    CopyAsHtml,
    PastePlain,
    Bold,
    Italic,
    InlineCode,
    Link,
    Quote,
    Bullet,
    Ordered,
    Task,
    Paragraph,
    Heading(u8),
    InsertTable,
    InsertCodeBlock,
    InsertDivider,
    InsertImage,
    TableRowAbove,
    TableRowBelow,
    TableRowDelete,
    TableColLeft,
    TableColRight,
    TableColDelete,
    MoveBlockUp,
    MoveBlockDown,
    MoveSectionUp,
    MoveSectionDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CtxItem {
    pub key: &'static str,
    pub action: CtxAction,
    pub sep_before: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CtxSub {
    pub key: &'static str,
    pub sep_before: bool,
    pub items: Vec<CtxItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CtxRow {
    Item(CtxItem),
    Sub(CtxSub),
}

impl CtxRow {
    pub fn sep_before(&self) -> bool {
        match self {
            CtxRow::Item(i) => i.sep_before,
            CtxRow::Sub(s) => s.sep_before,
        }
    }

    pub fn key(&self) -> &'static str {
        match self {
            CtxRow::Item(i) => i.key,
            CtxRow::Sub(s) => s.key,
        }
    }

    pub fn children(&self) -> Option<&[CtxItem]> {
        match self {
            CtxRow::Item(_) => None,
            CtxRow::Sub(s) => Some(&s.items),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CtxMenu {
    pub x: f32,
    pub y: f32,
    pub rows: Vec<CtxRow>,
    /// 展开着的子菜单（行的下标）
    pub sub_open: Option<usize>,
}

const fn item(key: &'static str, action: CtxAction, sep_before: bool) -> CtxItem {
    CtxItem {
        key,
        action,
        sep_before,
    }
}

fn sub(key: &'static str, sep_before: bool, items: Vec<CtxItem>) -> CtxRow {
    CtxRow::Sub(CtxSub {
        key,
        sep_before,
        items,
    })
}

fn insert_items() -> Vec<CtxItem> {
    vec![
        item("menu.table_insert", CtxAction::InsertTable, false),
        item("menu.code_block", CtxAction::InsertCodeBlock, false),
        item("menu.divider", CtxAction::InsertDivider, false),
        item("menu.insert_image", CtxAction::InsertImage, false),
    ]
}

fn clipboard(rows: &mut Vec<CtxRow>) {
    rows.push(CtxRow::Item(item("menu.cut", CtxAction::Cut, false)));
    rows.push(CtxRow::Item(item("menu.copy", CtxAction::Copy, false)));
    rows.push(CtxRow::Item(item("menu.paste", CtxAction::Paste, false)));
    rows.push(sub(
        "menu.copy_paste_as",
        false,
        vec![
            item("menu.copy_md", CtxAction::CopyAsMarkdown, false),
            item("menu.copy_html", CtxAction::CopyAsHtml, false),
            item("menu.paste_plain", CtxAction::PastePlain, false),
        ],
    ));
}

impl CtxMenu {
    pub fn new(x: f32, y: f32, kind: BlockKind) -> Self {
        let mut rows = Vec::new();
        clipboard(&mut rows);
        if kind == BlockKind::Table {
            rows.push(CtxRow::Item(item(
                "menu.table_row_above",
                CtxAction::TableRowAbove,
                true,
            )));
            rows.push(CtxRow::Item(item(
                "menu.table_row_below",
                CtxAction::TableRowBelow,
                false,
            )));
            rows.push(CtxRow::Item(item(
                "menu.table_row_delete",
                CtxAction::TableRowDelete,
                false,
            )));
            rows.push(CtxRow::Item(item(
                "menu.table_col_left",
                CtxAction::TableColLeft,
                true,
            )));
            rows.push(CtxRow::Item(item(
                "menu.table_col_right",
                CtxAction::TableColRight,
                false,
            )));
            rows.push(CtxRow::Item(item(
                "menu.table_col_delete",
                CtxAction::TableColDelete,
                false,
            )));
        } else {
            rows.push(CtxRow::Item(item("menu.bold", CtxAction::Bold, true)));
            rows.push(CtxRow::Item(item("menu.italic", CtxAction::Italic, false)));
            rows.push(CtxRow::Item(item(
                "menu.inline_code",
                CtxAction::InlineCode,
                false,
            )));
            rows.push(CtxRow::Item(item("menu.link", CtxAction::Link, false)));
            rows.push(CtxRow::Item(item("menu.quote", CtxAction::Quote, true)));
            rows.push(CtxRow::Item(item("menu.bullet", CtxAction::Bullet, false)));
            rows.push(CtxRow::Item(item(
                "menu.ordered",
                CtxAction::Ordered,
                false,
            )));
            rows.push(CtxRow::Item(item("menu.task", CtxAction::Task, false)));
            let mut levels = vec![item("menu.text", CtxAction::Paragraph, false)];
            for (level, key) in [
                (1, "menu.h1"),
                (2, "menu.h2"),
                (3, "menu.h3"),
                (4, "menu.h4"),
                (5, "menu.h5"),
                (6, "menu.h6"),
            ] {
                levels.push(item(key, CtxAction::Heading(level), false));
            }
            rows.push(sub("menu.paragraph", true, levels));
            // 段落 / 整节搬家：Typora 靠抓手拖，这里给出等价的菜单入口
            rows.push(sub(
                "menu.move",
                false,
                vec![
                    item("menu.move_block_up", CtxAction::MoveBlockUp, false),
                    item("menu.move_block_down", CtxAction::MoveBlockDown, false),
                    item("menu.move_section_up", CtxAction::MoveSectionUp, true),
                    item("menu.move_section_down", CtxAction::MoveSectionDown, false),
                ],
            ));
        }
        rows.push(sub("menu.insert", false, insert_items()));
        Self {
            x,
            y,
            rows,
            sub_open: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(menu: &CtxMenu) -> Vec<CtxAction> {
        menu.rows
            .iter()
            .flat_map(|r| match r {
                CtxRow::Item(i) => vec![i.action],
                CtxRow::Sub(s) => s.items.iter().map(|i| i.action).collect(),
            })
            .collect()
    }

    #[test]
    fn table_blocks_get_row_and_column_ops() {
        let a = actions(&CtxMenu::new(0.0, 0.0, BlockKind::Table));
        assert!(a.contains(&CtxAction::TableRowAbove));
        assert!(a.contains(&CtxAction::TableColDelete));
        assert!(!a.contains(&CtxAction::Heading(1)));
        assert!(!a.contains(&CtxAction::Quote));
        assert!(a.contains(&CtxAction::InsertTable));
    }

    #[test]
    fn text_blocks_follow_typora_groups() {
        let m = CtxMenu::new(0.0, 0.0, BlockKind::Paragraph);
        let a = actions(&m);
        for want in [
            CtxAction::Bold,
            CtxAction::Italic,
            CtxAction::InlineCode,
            CtxAction::Link,
            CtxAction::Quote,
            CtxAction::Bullet,
            CtxAction::Ordered,
            CtxAction::Task,
            CtxAction::Heading(6),
            CtxAction::InsertCodeBlock,
        ] {
            assert!(a.contains(&want), "缺 {want:?}");
        }
        assert_eq!(m.rows[0].key(), "menu.cut");
        assert!(m.rows.iter().any(|r| r.key() == "menu.paragraph"));
        assert!(m.rows.iter().any(|r| r.key() == "menu.insert"));
    }

    #[test]
    fn every_context_menu_key_is_translated() {
        // 新加菜单项忘配文案时，界面上会直接露出 key（menu.xxx），这条拦住它
        for kind in [BlockKind::Paragraph, BlockKind::Table] {
            let m = CtxMenu::new(0.0, 0.0, kind);
            for row in &m.rows {
                let mut keys = vec![row.key()];
                if let Some(items) = row.children() {
                    keys.extend(items.iter().map(|i| i.key));
                }
                for k in keys {
                    assert_ne!(crate::i18n::t(k), k, "右键菜单缺少翻译：{k}");
                }
            }
        }
    }
}
