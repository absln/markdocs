//! MarkDocs 编辑内核。
//!
//! 三条设计决策：
//!
//! 1. **文档模型优先，Markdown 只是序列化格式。**
//!    [`Block`] 存的是*剥掉标记*的纯文本 + [`Run`] 样式区间；`**`、`# ` 不进入模型。
//!    光标落入某块时，由 [`inline::inline_markers`] 现算出「幽灵标记」，参与排版但不改数据。
//!    这就是 Typora 的「光标处语法显形」，不需要维护两套 buffer。
//! 2. **三套偏移量实时互转**（UTF-8 / UTF-16 / 字素簇），见 [`offsets`]。
//! 3. **段落级排版缓存 + Fenwick 前缀高度**，见 [`layout::LayoutCache`]：
//!    改一个段落 = 一次段落重排 + O(log n) 高度更新，而不是整页重排。

pub mod cache;
pub mod editor;
pub mod export;
pub mod highlight;
pub mod import;
pub mod index;
pub mod inline;
pub mod layout;
pub mod math;
pub mod mermaid;
pub mod model;
pub mod project;
pub mod offsets;

pub use editor::{Caret, Editor};
pub use highlight::{code_tokens, CodeToken};
pub use layout::{LayoutCache, Line, Metrics, ParaLayout};
pub use model::{Block, BlockKind, Document, Lang, Run, Style};

