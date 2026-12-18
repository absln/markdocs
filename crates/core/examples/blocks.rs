//! 打出每个块的序号与开头，用来核对 `MARKDOCS_CARET` 该填哪个块号。
//! 用法：`cargo run -p markdocs-core --example blocks -- <file.md>`

use markdocs_core::Editor;

fn main() {
    let path = std::env::args().nth(1).expect("缺少文件路径");
    let src = std::fs::read_to_string(&path).expect("读不到文件");
    let e = Editor::from_markdown(&src);
    for (i, b) in e.doc.blocks.iter().enumerate() {
        let head: String = b.text.chars().take(18).collect();
        println!(
            "{i:>3} {:?} len={} indent={} {head}",
            b.kind,
            b.text.len(),
            b.indent
        );
    }
}
