//! 性能基线：解析 / 写回 / 导出三条热路径。
//!
//! 跑法：`cargo bench -p markdocs-core`
//! 目的不是追求数字好看，而是**每次改解析器或导出后能立刻看出有没有退化**：
//! 数值掉超过 10% 就该停下来查，而不是等用户抱怨卡了才发现。
//!
//! 语料是就地生成的 3 万字符「典型长文」：标题、段落、列表、代码块、表格、引用、
//! 行内加粗/链接混排——比真实文档略密集，偏向暴露解析器的坏情况。

use criterion::{Criterion, black_box, criterion_group, criterion_main};

use markdocs_core::export;
use markdocs_core::inline::{parse_document, serialize_document};
use markdocs_core::model::{Block, Document};

/// 造一篇有代表性的长文（约 1.2k 块 / 3 万字符）
fn corpus() -> String {
    let mut s = String::from("# 性能基线文档\n\n");
    for i in 0..300 {
        s.push_str(&format!("## 第 {i} 节\n\n"));
        s.push_str(
            "这一段里有 **加粗**、*斜体*、`行内码`、[链接](https://example.dev/x) 和 $x^2$，",
        );
        s.push_str("用来模拟真实中文段落的行内解析负担，长度大约两三行左右。\n\n");
        s.push_str(&format!(
            "- 列表项 {i}-1\n- 列表项 {i}-2\n- 列表项 {i}-3\n\n"
        ));
        s.push_str("```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n");
        s.push_str("| 列一 | 列二 |\n| --- | --- |\n| a | b |\n\n");
        s.push_str("> 引用一行，带 **粗体**。\n\n");
    }
    s
}

/// 解析结果 → 文档模型（和 `Editor::load` 里的组装方式一致）
fn to_doc(src: &str) -> Document {
    let mut d = Document::default();
    for (kind, inline, raw) in parse_document(src) {
        let id = d.alloc_id();
        let mut b = Block::new(id, kind, inline.text);
        b.runs = inline.runs;
        b.source = Some(raw);
        d.blocks.push(b);
    }
    d
}

fn bench_parse(c: &mut Criterion) {
    let src = corpus();
    c.bench_function("parse_document/30k", |b| {
        b.iter(|| black_box(parse_document(black_box(&src))))
    });
}

fn bench_serialize(c: &mut Criterion) {
    let src = corpus();
    let doc = to_doc(&src);
    c.bench_function("serialize_document/1.2k", |b| {
        b.iter(|| black_box(serialize_document(black_box(&doc))))
    });
}

fn bench_export(c: &mut Criterion) {
    let src = corpus();
    let doc = to_doc(&src);
    c.bench_function("to_html/1.2k", |b| {
        b.iter(|| black_box(export::to_html(black_box(&doc), "基线")))
    });
}

criterion_group!(benches, bench_parse, bench_serialize, bench_export);
criterion_main!(benches);
