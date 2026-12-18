//! 往返验证：读一个 .md → 只改一个块 → 再序列化回来。
//!
//! 想证明的是 `Block.source` 机制：没碰过的块原样写回（缩进、列表符号、代码块内容都不变），
//! 只有真正编辑过的那一块按文档模型重新序列化。
//!
//! 用法：`cargo run -p markdocs-core --example roundtrip -- README.md`

use std::env;

use markdocs_core::inline;
use markdocs_core::model::{Block, Document};
use markdocs_core::{Editor, Metrics};

fn main() {
    let path = env::args().nth(1).expect("用法: roundtrip <file.md>");
    let src = std::fs::read_to_string(&path).expect("读不到文件");

    let mut doc = Document::default();
    for (kind, inl, raw) in inline::parse_document(&src) {
        let id = doc.alloc_id();
        let mut b = Block::new(id, kind, inl.text);
        b.runs = inl.runs;
        b.images = inl.images;
        b.links = inl.links;
        b.source = Some(raw.clone());
        // 和 `Editor::from_markdown` 保持同一套：缩进算进块里，
        // 否则「编辑过的嵌套项」写回时会被拍平，看不出是缩进丢了还是本来没有
        b.indent = inline::indent_level(&raw);
        doc.blocks.push(b);
    }

    let mut ed = Editor::new(doc, Metrics::default());
    let before = ed.markdown();
    println!("块数 = {}", ed.doc.blocks.len());

    // 找到第一段普通文字，在开头插一句话——只有一个块应该发生变化
    let target = ed
        .doc
        .blocks
        .iter()
        .position(|b| matches!(b.kind, markdocs_core::BlockKind::Paragraph) && !b.text.is_empty())
        .expect("没有普通段落");
    ed.set_caret(target, 0);
    ed.insert_text("【插入测试】");

    let after = ed.markdown();

    let diff: Vec<usize> = before
        .lines()
        .zip(after.lines())
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, _)| i)
        .collect();
    println!("变化的行号 = {:?}", diff);
    println!("--- 前 400 字符 ---");
    println!("{}", head(&before, 400));
    println!("--- 修改后同位置 ---");
    println!("{}", head(&after, 400));
}

/// 按字节预算截断，但不切断多字节字符
fn head(s: &str, n: usize) -> &str {
    let mut k = s.len().min(n);
    while k > 0 && !s.is_char_boundary(k) {
        k -= 1;
    }
    &s[..k]
}
