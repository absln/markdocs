//! 把 HTML / DOCX / PDF 转成 Markdown 并打印，用来肉眼检查转换结果。
//!
//! ```text
//! cargo run -q -p markdocs-core --example import -- .\demo-import.docx
//! ```

fn main() {
    let path = match std::env::args().nth(1) {
        Some(p) => std::path::PathBuf::from(p),
        None => {
            eprintln!("用法: import <文件.html|.docx|.pdf|.md>");
            return;
        }
    };
    match markdocs_core::import::from_path(&path) {
        Ok(imp) => {
            println!(
                "=== {} → {} ===",
                path.display(),
                markdocs_core::import::target_path(&path).display()
            );
            println!("{}", imp.markdown);
            println!(
                "=== {} 字 / {} 段资源 ===",
                imp.markdown.chars().count(),
                imp.assets.len()
            );
            for (name, data) in &imp.assets {
                println!("  {name}  {} bytes", data.len());
            }
            if !imp.note.is_empty() {
                println!("note: {}", imp.note);
            }
        }
        Err(e) => eprintln!("失败：{e}"),
    }
}
