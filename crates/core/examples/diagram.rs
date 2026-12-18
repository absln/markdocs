//! 把 Mermaid 图的排版结果打出来，肉眼核对节点与标签坐标
//!
//! 用法：`cargo run -p markdocs-core --example diagram -- demo-mermaid.md`
use std::env;

use markdocs_core::layout::Metrics;
use markdocs_core::mermaid;

fn main() {
    let path = env::args()
        .nth(1)
        .unwrap_or_else(|| "demo-mermaid.md".into());
    let src = std::fs::read_to_string(&path).expect("读不到文件");
    let m = Metrics::default();
    // 只取文件里第一个 ```mermaid 块
    let mut lines = src.lines();
    let mut block: Vec<&str> = Vec::new();
    let mut inside = false;
    for l in lines.by_ref() {
        let t = l.trim();
        if t.starts_with("```") {
            if inside {
                break;
            }
            inside = t.contains("mermaid");
            continue;
        }
        if inside {
            block.push(l);
        }
    }
    let text = block.join("\n");
    match mermaid::layout(&text, &m, 14.5) {
        Some(d) => {
            println!("画布 {:.0} x {:.0}", d.w, d.h);
            for (i, s) in d.shapes.iter().enumerate() {
                println!(
                    "形 {i:2} closed={} fill={} pts={:?}",
                    s.closed,
                    s.fill,
                    s.pts
                        .iter()
                        .map(|p| (p.0 as i32, p.1 as i32))
                        .collect::<Vec<_>>()
                );
            }
            for g in &d.glyphs {
                println!(
                    "字 {:<6} x={:6.1} y={:6.1} baseline size={:.1}",
                    g.text, g.x, g.y, g.size
                );
            }
        }
        None => println!("解析不了"),
    }
}
