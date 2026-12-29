//! 标题自动编号：纯显示层的编号串，一个字节都不写进 `.md`。
//!
//! 编号跟着文档结构走，所以它由块序列算出，而不是存字段——增删标题、
//! 拖整节搬家之后编号立刻正确，也不会出现「编号和标题内容对不上」的脏数据。

use crate::model::{Block, BlockKind};

/// 每个标题块的编号：`(块下标, "1.2.3")`，按文档顺序。
///
/// 跳级用 0 补位（H1 之后直接来 H3 记 `1.0.1`），和 Word / Typora 的口径一致；
/// 回退到浅层会把深层计数清零，所以「1.1.1 之后来 H1」是 `2` 而不是 `1.1.1.2`。
pub fn headings(blocks: &[Block]) -> Vec<(usize, String)> {
    let mut counters = [0u32; 6];
    let mut out = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let BlockKind::Heading(level) = b.kind else {
            continue;
        };
        let l = (level.clamp(1, 6) - 1) as usize;
        counters[l] += 1;
        counters[l + 1..].fill(0);
        let mut s = String::new();
        for (k, c) in counters[..=l].iter().enumerate() {
            if k > 0 {
                s.push('.');
            }
            s.push_str(&c.to_string());
        }
        out.push((i, s));
    }
    out
}

/// 编号栏该留多宽：按最长编号串估（编号是数字与点，窄），
/// 视图层拿它设 `Metrics::heading_gutter`，全篇标题因此左对齐。
pub fn gutter_width(numbers: &[(usize, String)], char_w: f32) -> f32 {
    let max = numbers
        .iter()
        .map(|(_, s)| s.chars().count())
        .max()
        .unwrap_or(0);
    if max == 0 {
        return 0.0;
    }
    max as f32 * char_w + char_w
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;

    fn blocks_of(src: &str) -> Vec<Block> {
        Editor::from_markdown(src).doc.blocks
    }

    #[test]
    fn numbers_follow_nesting_and_reset_deeper_levels() {
        let blocks =
            blocks_of("# 一\n甲\n\n## 一甲\n乙\n\n### 一甲一\n丙\n\n## 一乙\n丁\n\n# 二\n戊\n");
        let nums = headings(&blocks);
        let got: Vec<&str> = nums.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(got, ["1", "1.1", "1.1.1", "1.2", "2"]);
    }

    #[test]
    fn skipped_levels_keep_zero_placeholders() {
        let blocks = blocks_of("# 一\n\n### 深\n");
        let nums = headings(&blocks);
        assert_eq!(nums.last().map(|(_, s)| s.as_str()), Some("1.0.1"));
    }

    #[test]
    fn gutter_grows_with_the_longest_number() {
        let nums = vec![(0, "1".to_string()), (3, "2.10.3".to_string())];
        assert_eq!(gutter_width(&nums, 10.0), 6.0 * 10.0 + 10.0);
        assert_eq!(gutter_width(&[], 10.0), 0.0);
    }
}
