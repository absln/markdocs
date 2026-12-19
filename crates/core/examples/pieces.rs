//! 打印某个块的每个行片段（Piece）的 x / 宽度，用来排查行内图文混排。
//!
//! 用法：`cargo run -p markdocs-core --example pieces -- demo-inline.md 1`

use std::env;

use markdocs_core::inline;
use markdocs_core::layout::{Metrics, Piece, layout_block};
use markdocs_core::model::Block;

fn main() {
    let path = env::args().nth(1).expect("用法: pieces <file.md> <块序号>");
    let want: usize = env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let src = std::fs::read_to_string(&path).expect("读不到文件");
    let m = Metrics::default();
    for (idx, (kind, inl, _raw)) in inline::parse_document(&src).into_iter().enumerate() {
        if idx != want {
            continue;
        }
        let mut b = Block::new(0, kind, inl.text);
        b.runs = inl.runs;
        b.images = inl.images;
        b.images.iter_mut().for_each(|im| {
            if im.size.is_none() {
                im.size = Some((72.0, 24.0));
            }
        });
        println!("块 {idx} 类型 {kind:?} 字节数 {}", b.text.len());
        let lay = layout_block(&b, &m, &[]);
        for (li, l) in lay.lines.iter().enumerate() {
            println!(
                "  行 {li}: 字节 {}..{} 宽 {:.1} 高 {:.1} 片段 {}",
                l.start,
                l.end,
                l.width,
                l.h,
                l.pieces.len()
            );
            for p in &l.pieces {
                match p {
                    Piece::Text { start, end, x } => {
                        println!("    文本 {start}..{end} x={x:.1}")
                    }
                    Piece::Image { pos, x, w, h } => {
                        println!("    图片 pos={pos} x={x:.1} {w:.0}x{h:.0}")
                    }
                }
            }
        }
    }
}
