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
