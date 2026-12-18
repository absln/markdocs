//! 把公式排版结果打出来，肉眼核对坐标
use markdocs_core::layout::Metrics;
use markdocs_core::math::{layout, parse};

fn dump(src: &str) {
    let m = Metrics::default();
    let e = parse(src);
    let b = layout(&e, &m, 17.0);
    println!("--- {src}");
    println!("w={:.1} asc={:.1} desc={:.1}", b.w, b.asc, b.desc);
    for it in &b.items {
        match &it.glyph {
            Some(g) => println!(
                "  glyph {:<8} x={:7.1} y={:7.1} asc={:5.1} size={:5.1} italic={}",
                g.text, it.x, it.y, it.asc, g.size, g.italic
            ),
            None => println!(
                "  line  x={:7.1} y={:7.1} w={:6.1} h={:.1}",
                it.x, it.y, it.w, it.h
            ),
        }
    }
}

fn main() {
    dump(r"\sum_{i=1}^{n} i");
    dump(r"\sqrt{x^2 + y^2}");
}
