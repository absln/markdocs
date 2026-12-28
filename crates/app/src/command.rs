//! Ctrl+Shift+P 命令面板：`keymap::BINDS` 里每个动作一行，选中即派发。
//!
//! 不另抄一份动作表——键盘、设置页、菜单、命令面板四处共用同一份 `BINDS`，
//! 改一个动作只动一处。渲染在 `render.rs`，派发在 `main.rs`。

use crate::i18n::t;
use crate::keymap;

#[derive(Default)]
pub struct CommandPalette {
    pub open: bool,
    pub query: String,
    pub cur: usize,
}

impl CommandPalette {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.query.clear();
        self.cur = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.cur = 0;
    }

    pub fn push(&mut self, s: &str) {
        self.query.push_str(s);
        self.cur = 0;
    }

    pub fn pop(&mut self) {
        self.query.pop();
        self.cur = 0;
    }

    pub fn next(&mut self) {
        let n = self.hits().len();
        if n > 0 {
            self.cur = (self.cur + 1) % n;
        }
    }

    pub fn prev(&mut self) {
        let n = self.hits().len();
        if n > 0 {
            self.cur = (self.cur + n - 1) % n;
        }
    }

    /// Enter 要执行的动作 id。`cur` 越界（过滤后变短）时落到第一行。
    pub fn selected(&self) -> Option<&'static str> {
        let hits = self.hits();
        hits.get(self.cur).or_else(|| hits.first()).copied()
    }

    /// 命中按相关度分档：文案前缀 > 文案包含 > 快捷键包含 > 分组包含。
    pub fn hits(&self) -> Vec<&'static str> {
        let q = self.query.trim().to_lowercase();
        let mut rows: Vec<(u8, &'static str)> = keymap::BINDS
            .iter()
            .filter_map(|b| {
                if q.is_empty() {
                    return Some((0, b.id));
                }
                let label = t(b.label).to_lowercase();
                let keys = keymap::pretty(&keymap::keys_of(b.id)).to_lowercase();
                let rank = if label.starts_with(&q) {
                    1
                } else if label.contains(&q) {
                    2
                } else if keys.contains(&q) {
                    3
                } else if t(b.group).to_lowercase().contains(&q) {
                    4
                } else {
                    return None;
                };
                Some((rank, b.id))
            })
            .collect();
        rows.sort_by_key(|r| r.0);
        rows.into_iter().map(|r| r.1).collect()
    }

    /// `(文案, 分组, 当前键, 是否选中)`，与文件面板的行口径一致。
    pub fn rows(&self) -> Vec<(String, String, String, bool)> {
        self.hits()
            .into_iter()
            .enumerate()
            .map(|(i, id)| {
                let (label, group) = keymap::def_of(id)
                    .map(|b| (t(b.label).to_string(), t(b.group).to_string()))
                    .unwrap_or_default();
                let keys = keymap::pretty(&keymap::keys_of(id));
                (label, group, keys, i == self.cur)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Vec<&'static str> {
        keymap::BINDS.iter().map(|b| b.id).collect()
    }

    #[test]
    fn empty_query_lists_every_binding_in_table_order() {
        let p = CommandPalette::default();
        assert_eq!(p.hits(), ids());
    }

    #[test]
    fn query_prefers_label_prefix_over_substring() {
        let mut p = CommandPalette::default();
        p.push("表格");
        let hits = p.hits();
        assert!(!hits.is_empty(), "没命中任何命令");
        // 第一行必须是文案含「表格」的命令，而不是分组里碰巧带这两个字的
        let first = hits[0];
        let label = keymap::def_of(first).map(|b| t(b.label)).unwrap_or("");
        assert!(label.contains("表格"), "首行是 {label}");
    }

    #[test]
    fn unmatched_query_yields_no_rows_and_no_selection() {
        let mut p = CommandPalette::default();
        p.push("绝不存在的命令名");
        assert!(p.hits().is_empty());
        assert_eq!(p.selected(), None);
        assert!(p.rows().is_empty());
    }

    #[test]
    fn cursor_wraps_and_falls_back_to_first_row() {
        let mut p = CommandPalette::default();
        let n = p.hits().len();
        p.next();
        assert_eq!(p.cur, 1 % n);
        p.prev();
        assert_eq!(p.cur, 0);
        p.prev();
        assert_eq!(p.cur, n - 1);
        // 过滤后行数变少，cur 越界时要落到第一行而不是 None
        p.push("表格");
        p.cur = 999;
        assert!(p.selected().is_some());
    }

    #[test]
    fn toggle_and_close_clear_the_query() {
        let mut p = CommandPalette::default();
        p.toggle();
        assert!(p.open);
        p.push("x");
        p.close();
        assert!(!p.open && p.query.is_empty() && p.cur == 0);
    }
}
