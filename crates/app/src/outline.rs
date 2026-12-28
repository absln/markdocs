//! 篇内大纲的纯逻辑：当前小节、过滤。
//!
//! 做成自由函数是因为它们只吃数字和字符串，单测不需要窗口。

/// 大纲标题是否命中过滤词（空串全命中，大小写不敏感）
pub(crate) fn outline_matches(text: &str, needle: &str) -> bool {
    needle.is_empty() || text.to_lowercase().contains(needle)
}

/// 视野顶部块 → 当前小节的标题行下标（块号不超过顶部的最后一个标题）
pub(crate) fn outline_active(headings: &[(usize, u8, String)], top_block: usize) -> Option<usize> {
    headings.iter().rposition(|(idx, _, _)| *idx <= top_block)
}

/// 折叠之后还该显示哪些行：`(行下标, 有子标题, 是折叠着的父)`。
/// `folded` 记的是被折叠的标题所在行号。
pub(crate) fn outline_visible(
    rows: &[(usize, u8, String)],
    folded: &std::collections::HashSet<usize>,
) -> Vec<(usize, bool, bool)> {
    let mut out = Vec::with_capacity(rows.len());
    // 跳过的层级：折叠某行后，深于它的后续标题都藏起来，直到遇到同级或更高级
    let mut hidden_below: Option<u8> = None;
    for (i, (_, level, _)) in rows.iter().enumerate() {
        if let Some(h) = hidden_below {
            if *level > h {
                continue;
            }
            hidden_below = None;
        }
        let has_child = rows.get(i + 1).is_some_and(|(_, l, _)| *l > *level);
        let is_folded = folded.contains(&i);
        out.push((i, has_child, is_folded));
        if is_folded {
            hidden_below = Some(*level);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn rows() -> Vec<(usize, u8, String)> {
        vec![
            (0, 1, "一".into()),
            (2, 2, "一甲".into()),
            (4, 3, "一甲一".into()),
            (6, 2, "一乙".into()),
            (8, 1, "二".into()),
        ]
    }

    #[test]
    fn folded_parent_hides_deeper_headings_only() {
        let r = rows();
        let none = HashSet::new();
        let all = outline_visible(&r, &none);
        assert_eq!(all.len(), 5);
        assert!(all[0].1, "一级标题有子项");
        assert!(!all[2].1, "三级标题没有子项");

        // 折叠「一甲」：只藏「一甲一」
        let mut f = HashSet::new();
        f.insert(1);
        let v: Vec<usize> = outline_visible(&r, &f).iter().map(|(i, _, _)| *i).collect();
        assert_eq!(v, vec![0, 1, 3, 4]);

        // 折叠「一」：二以下的都藏
        let mut f = HashSet::new();
        f.insert(0);
        let v: Vec<usize> = outline_visible(&r, &f).iter().map(|(i, _, _)| *i).collect();
        assert_eq!(v, vec![0, 4]);
    }
}
