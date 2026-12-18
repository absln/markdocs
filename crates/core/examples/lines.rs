//! 看某一段在给定宽度下的断行结果，用于核对视图与核心是否一致。
//! 用法：`cargo run -p markdocs-core --example lines -- "要排版的文字" 604`

use markdocs_core::inline;
use markdocs_core::layout::{layout_block, Metrics};
use markdocs_core::model::Block;

fn main() {
    let mut args = std::env::args().skip(1);
    let text = args.next().expect("缺少文本");
    let width: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(604.0);

    let inl = inline::parse(&text);
    let mut b = Block::new(1, markdocs_core::BlockKind::Paragraph, inl.text);
    b.runs = inl.runs;
    let m = Metrics {
        max_width: width,
        measure: None,
        ..Default::default()
    };
    let l = layout_block(&b, &m, &[]);
    println!("行数={} 高度={:.1}", l.lines.len(), l.height);
    for (i, line) in l.lines.iter().enumerate() {
        println!(
            "L{i}: w={:.1} {:?}",
            line.width,
            &b.text[line.start..line.end]
        );
    }
}
