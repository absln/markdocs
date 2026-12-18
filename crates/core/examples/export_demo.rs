//! 导出验收：把同一本示例书按四种目标各生成一份产物写到指定目录，
//! 供人工/脚本用外部工具（unzip、XML 解析器、Word、浏览器）检查真实文件。
//!
//! 用法：`cargo run -q -p markdocs-core --example export_demo -- <输出目录>`（默认 `target/export-demo`）

use std::path::PathBuf;

use markdocs_core::export::{build_bundle, Target};

/// 1x1 透明 PNG，做内嵌图片测试足够
const TINY_PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R',
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, b'I', b'D', b'A', b'T', 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xae,
    0x42, 0x60, 0x82,
];

fn sample_book() -> markdocs_core::export::Book {
    let mut book = markdocs_core::export::Book::new("仙坪谷")
        .with_author("测试作者")
        .with_meta("简介", "一本用于导出验收的示例书。");
    book.push_image("./images/a.png", TINY_PNG.to_vec());

    book.push_chapter(
        "第一章 山雾",
        "01-山雾.md",
        "# 第一章 山雾\n\n清晨的雾漫过山谷，见 [[第二章]] 与 **旧桥**。\n\n- 第一项\n- 第二项\n\n![插图](./images/a.png)\n",
    );
    book.push_chapter(
        "第二章 旧桥",
        "02-旧桥.md",
        "# 第二章 旧桥\n\n| 列一 | 列二 |\n| --- | --- |\n| 甲 | 乙 |\n\n回到 [[01-山雾]]，脚注[^1]。\n\n[^1]: 这是脚注内容。\n",
    );
    book
}

fn main() {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/export-demo"));
    let book = sample_book();
    let mut wrote = 0usize;

    for target in [Target::Html, Target::Docx, Target::Epub, Target::Site] {
        let bundle = build_bundle(target, &book);
        let sub = dir.join(format!("{target:?}").to_lowercase());
        for (rel, data) in &bundle.files {
            let path = sub.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("创建输出目录");
            }
            std::fs::write(&path, data).expect("写导出文件");
            wrote += 1;
        }
        println!(
            "{target:?}: {} 个文件 → {}",
            bundle.files.len(),
            sub.display()
        );
        for w in &bundle.warnings {
            println!("  告警: {w}");
        }
    }
    println!("共输出 {wrote} 个文件到 {}", dir.display());
}
