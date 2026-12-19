//! 中西文自动间距（盘古之白）的对拍脚本：同一段话，开/关各排一遍，
//! 打印每行宽度与片段切分数，用数字证明「空隙确实进了排版」而不是只在绘制时偏移。
//!
//! ```powershell
//! $env:Path += ";$env:USERPROFILE\.cargo\bin"
//! cd D:\dev\MarkDocs
//! cargo run -q -p markdocs-core --example pangu
//! ```

use markdocs_core::layout::{Metrics, Piece, layout_block};
use markdocs_core::model::{Block, BlockKind};

fn main() {
    let samples = [
        (
            "中英混排",
            "中文English混排，行内 `code` 不算，标点，。也不加。",
        ),
        ("数字", "第 3 章有 12 个表，版本 1.98 之后再说。"),
        ("纯中文", "这一段全是中文，没有任何拉丁字母和数字。"),
        ("纯英文", "This line has no CJK at all, only latin words."),
    ];

    for (name, text) in samples {
        let on = Metrics {
            max_width: 240.0,
            ..Metrics::default()
        };
        let off = Metrics {
            max_width: 240.0,
            pangu: false,
            ..Metrics::default()
        };
        let b = Block::new(1, BlockKind::Paragraph, text);
        let lo = layout_block(&b, &on, &[]);
        let lf = layout_block(&b, &off, &[]);
        let pieces = |l: &markdocs_core::layout::ParaLayout| -> usize {
            l.lines
                .iter()
                .map(|line| {
                    line.pieces
                        .iter()
                        .filter(|p| matches!(p, Piece::Text { .. }))
                        .count()
                })
                .sum()
        };
        let w_on: f32 = lo.lines.iter().map(|l| l.width).sum();
        let w_off: f32 = lf.lines.iter().map(|l| l.width).sum();
        println!("== {name} ==");
        println!("  文本：{text}");
        println!(
            "  行数 {} → {} · 文本片段 {} → {} · 各行宽度合计 {:.1} → {:.1}",
            lf.lines.len(),
            lo.lines.len(),
            pieces(&lf),
            pieces(&lo),
            w_off,
            w_on
        );
        for (i, line) in lo.lines.iter().enumerate() {
            let t: String = text[line.start.min(text.len())..line.end.min(text.len())].to_string();
            println!("  行{i}: 宽 {:.1} · {t}", line.width);
        }
    }
}
