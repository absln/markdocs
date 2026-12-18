//! 表格排查用：打印每块的类型、网格是否解析出来、排版给出的二维几何。
use markdocs_core::editor::Editor;

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "demo-table.md".into());
    let src = std::fs::read_to_string(&path).unwrap();
    let mut e = Editor::from_markdown(&src);
    e.layout.set_max_width(760.0, &e.doc.blocks);
    for (i, b) in e.doc.blocks.iter().enumerate() {
        let l = e.layout.get(i, b);
        println!(
            "块{i}: kind={:?} text.len={} table={} layout.table={} height={:.1}",
            b.kind,
            b.text.len(),
            b.table.is_some(),
            l.table.is_some(),
            l.height
        );
        if let Some(t) = &b.table {
            println!("   header={:?} rows={}", t.header, t.rows.len());
        }
        if let Some(g) = &l.table {
            println!(
                "   col_w={:?} rows={} row_h={:.1} row_hs={:?}",
                g.col_w, g.rows, g.row_h, g.row_hs
            );
            for r in 0..g.rows {
                let mut cells: Vec<String> = Vec::new();
                for c in 0..g.col_w.len() {
                    let text = g
                        .cell(r, c)
                        .map(|cell| {
                            cell.lines
                                .iter()
                                .map(|l| {
                                    l.spans
                                        .iter()
                                        .map(|s| {
                                            if s.style.code {
                                                format!("`{}`", s.text)
                                            } else if s.style.bold {
                                                format!("**{}**", s.text)
                                            } else if s.style.strike {
                                                format!("~~{}~~", s.text)
                                            } else {
                                                s.text.clone()
                                            }
                                        })
                                        .collect::<String>()
                                })
                                .collect::<Vec<_>>()
                                .join(" ⏎ ")
                        })
                        .unwrap_or_default();
                    cells.push(text);
                }
                println!("   {cells:?}");
            }
        }
    }
}
