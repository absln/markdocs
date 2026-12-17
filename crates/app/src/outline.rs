//! 篇内大纲的纯逻辑：命中行、跟随滚动、过滤。
//!
//! 做成自由函数是因为它们只吃数字和字符串，单测不需要窗口。

use crate::{OUTLINE_ROW_H, OUTLINE_TOP};

pub(crate) fn outline_row_index(rel_y: f32, count: usize) -> Option<usize> {
    let rel = rel_y - OUTLINE_TOP;
    if rel < 0.0 {
        return None;
    }
    let row = (rel / OUTLINE_ROW_H) as usize;
    if row < count {
        Some(row)
    } else {
        None
    }
}

/// 大纲标题是否命中过滤词（空串全命中，大小写不敏感）
pub(crate) fn outline_matches(text: &str, needle: &str) -> bool {
    needle.is_empty() || text.to_lowercase().contains(needle)
}

/// 视野顶部块 → 当前小节的标题行下标（块号不超过顶部的最后一个标题）
pub(crate) fn outline_active(headings: &[(usize, u8, String)], top_block: usize) -> Option<usize> {
    headings
        .iter()
        .rposition(|(idx, _, _)| *idx <= top_block)
}

/// 让高亮行留在视口里所需的滚动行偏移（0 到 total-visible 之间）
pub(crate) fn outline_follow(active: Option<usize>, total: usize, visible: f32, cur: f32) -> f32 {
    let max_s = (total as f32 - visible).max(0.0);
    let mut s = cur.clamp(0.0, max_s);
    if let Some(ar) = active {
        let ar = ar as f32;
        if ar < s {
            s = ar;
        } else if ar > s + visible - 1.0 {
            s = ar - visible + 1.0;
        }
    }
    s.clamp(0.0, max_s)
}

