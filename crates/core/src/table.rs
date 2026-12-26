//! 表格块的行列操作。
//!
//! 表格块的正文是扁平 TSV（`\t` 分列、`\n` 分行，第 0 行是表头），
//! 所以增删行列只是改这一块文本，光标、选区、撤销全都沿用正文那一套。

use crate::model::tsv_rows;

fn to_tsv(rows: &[Vec<String>]) -> String {
    rows.iter()
        .map(|r| r.join("\t"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 光标所在的 (行, 列)。
pub fn cell(tsv: &str, byte: usize) -> (usize, usize) {
    let (row, col, _) = crate::layout::TableLayout::cell_at(tsv, byte);
    (row, col)
}

/// 单元格的字节区间。
pub fn span(tsv: &str, row: usize, col: usize) -> (usize, usize) {
    let (start, text) = crate::layout::TableLayout::cell_text(tsv, row, col);
    (start, start + text.len())
}

/// Tab：下一格的起点；末格返回 `None`，调用方去补一行。
pub fn next_cell(tsv: &str, byte: usize) -> Option<usize> {
    let rows = tsv_rows(tsv);
    let (row, col) = cell(tsv, byte);
    if col + 1 < rows.get(row).map_or(0, Vec::len) {
        return Some(span(tsv, row, col + 1).0);
    }
    (row + 1 < rows.len()).then(|| span(tsv, row + 1, 0).0)
}

/// Shift+Tab：上一格的起点；首格返回 `None`。
pub fn prev_cell(tsv: &str, byte: usize) -> Option<usize> {
    let rows = tsv_rows(tsv);
    let (row, col) = cell(tsv, byte);
    if col > 0 {
        return Some(span(tsv, row, col - 1).0);
    }
    let last = rows.get(row.wrapping_sub(1)).map_or(0, Vec::len);
    (row > 0).then(|| span(tsv, row - 1, last.saturating_sub(1)).0)
}

/// 第 `after` 行之后插一行空格子。
pub fn insert_row(tsv: &str, after: usize) -> String {
    let mut rows = tsv_rows(tsv);
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1);
    let at = (after + 1).min(rows.len());
    rows.insert(at, vec![String::new(); cols]);
    to_tsv(&rows)
}

/// 删一行；表头不删，只剩表头时不删。
pub fn delete_row(tsv: &str, row: usize) -> Option<String> {
    let mut rows = tsv_rows(tsv);
    if row == 0 || rows.len() <= 2 {
        return None;
    }
    rows.remove(row.min(rows.len() - 1));
    Some(to_tsv(&rows))
}

/// 第 `at` 列之前插一列。
pub fn insert_col(tsv: &str, at: usize) -> String {
    let mut rows = tsv_rows(tsv);
    for r in &mut rows {
        let at = at.min(r.len());
        r.insert(at, String::new());
    }
    to_tsv(&rows)
}

/// 删第 `at` 列；只剩一列时不删。
pub fn delete_col(tsv: &str, at: usize) -> Option<String> {
    let mut rows = tsv_rows(tsv);
    if rows.iter().map(Vec::len).max().unwrap_or(0) <= 1 {
        return None;
    }
    for r in &mut rows {
        if at < r.len() {
            r.remove(at);
        }
    }
    Some(to_tsv(&rows))
}

/// 空表：`cols` 列，表头加一行空格子。
pub fn empty(cols: usize) -> String {
    let cols = cols.max(1);
    let row = vec![String::new(); cols];
    to_tsv(&[row.clone(), row])
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "a\tb\nc\td";

    #[test]
    fn cells_navigate_in_reading_order() {
        assert_eq!(cell(T, 0), (0, 0));
        assert_eq!(next_cell(T, 0), Some(2));
        assert_eq!(next_cell(T, 2), Some(4));
        assert_eq!(next_cell(T, 6), None);
        assert_eq!(prev_cell(T, 6), Some(4));
        assert_eq!(prev_cell(T, 4), Some(2));
        assert_eq!(prev_cell(T, 0), None);
        // 格内任意位置都跳到相邻格的起点
        assert_eq!(next_cell(T, 1), Some(2));
        assert_eq!(prev_cell(T, 2), Some(0));
    }

    #[test]
    fn row_and_col_edits_keep_grid_rectangular() {
        assert_eq!(insert_row(T, 0), "a\tb\n\t\nc\td");
        assert_eq!(insert_col(T, 1), "a\t\tb\nc\t\td");
        assert_eq!(delete_col("a\tb\tc\nd\te\tf", 1), Some("a\tc\nd\tf".into()));
        assert_eq!(delete_row("a\n1\n2", 1), Some("a\n2".into()));
    }

    #[test]
    fn last_row_and_last_col_stay() {
        assert_eq!(delete_row("a\n1", 1), None);
        assert_eq!(delete_row(T, 0), None);
        assert_eq!(delete_col("a\nb", 0), None);
    }

    #[test]
    fn empty_table_has_header_and_one_row() {
        assert_eq!(empty(2), "\t\n\t");
        assert_eq!(empty(0), "\n");
    }
}
