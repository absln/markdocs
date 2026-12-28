//! 延迟基准与门禁：打开（解析+组装）/ 保存（序列化）/ 导出（HTML）三条热路径的 p50–p99。
//!
//! 跑法：
//!   cargo run -p markdocs-core --release --example latency              # 30k 字符档，出表
//!   cargo run -p markdocs-core --release --example latency -- --scale 1g
//!   cargo run -p markdocs-core --release --example latency -- --gate     # CI 用，超阈值退出 1
//!
//! 门禁只认 30k 档：CI runner 的机器性能不固定，阈值留了足够余量，只拦数量级退化。

use std::hint::black_box;
use std::time::Instant;

use markdocs_core::export;
use markdocs_core::inline::{parse_document, serialize_document};
use markdocs_core::model::{Block, Document};

/// 语料单元：标题 / 中文段落 / 列表 / 代码块 / 表格 / 引用混排
fn unit(i: usize) -> String {
    format!(
        "## 第 {i} 节\n\n这一段里有 **加粗**、*斜体*、`行内码`、[链接](https://example.dev/x) 和 $x^2$，\
         用来模拟真实中文段落的行内解析负担，长度大约两三行左右。\n\n\
         - 列表项 {i}-1\n- 列表项 {i}-2\n- 列表项 {i}-3\n\n\
         ```rust\nfn main() {{\n    println!(\"hello\");\n}}\n```\n\n\
         | 列一 | 列二 |\n| --- | --- |\n| a | b |\n\n\
         > 引用一行，带 **粗体**。\n\n"
    )
}

fn corpus(target_bytes: usize) -> String {
    let mut s = String::with_capacity(target_bytes + 4096);
    s.push_str("# 性能基线文档\n\n");
    let mut i = 0;
    while s.len() < target_bytes {
        s.push_str(&unit(i));
        i += 1;
    }
    s
}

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

/// p50 / p99（毫秒），单位统一便于跨档位比较
fn sample(reps: usize, mut f: impl FnMut()) -> (f64, f64) {
    f();
    let mut ms: Vec<f64> = (0..reps)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| ms[((ms.len() as f64 - 1.0) * q).round() as usize];
    (at(0.5), at(0.99))
}

/// 300k 档的门禁阈值（毫秒）：p50 上限 / p99 上限。
/// 本机实测约 7.5 / 0.5 / 2.8，阈值留 3–8 倍余量吸收 runner 性能差，只拦数量级退化。
const GATE: [(&str, f64, f64); 3] = [
    ("打开", 30.0, 80.0),
    ("保存", 8.0, 24.0),
    ("导出", 15.0, 40.0),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let gate = args.iter().any(|a| a == "--gate");
    let explicit_scale = args.iter().position(|a| a == "--scale");
    let scale = explicit_scale
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
        // 门禁默认用 300k 档：30k 太小，看不出退化；本机也只需十几毫秒。
        .unwrap_or(if gate { "300k" } else { "30k" });
    let target: usize = match scale {
        "30k" => 30_000,
        "300k" => 300_000,
        "1m" => 1_000_000,
        "10m" => 10_000_000,
        other => {
            eprintln!("未知档位 {other}：可选 30k / 300k / 1m / 10m");
            std::process::exit(2);
        }
    };
    let reps = if target <= 300_000 { 30 } else { 5 };

    let started = Instant::now();
    let src = corpus(target);
    let doc = to_doc(&src);
    println!(
        "{} 档：{} 字符 / {} 块，语料准备 {:.1}s",
        scale,
        src.len(),
        doc.blocks.len(),
        started.elapsed().as_secs_f64()
    );

    let (open_p50, open_p99) = sample(reps, || {
        black_box(to_doc(black_box(&src)));
    });
    let (save_p50, save_p99) = sample(reps, || {
        black_box(serialize_document(black_box(&doc)));
    });
    let (html_p50, html_p99) = sample(reps, || {
        black_box(export::to_html(black_box(&doc), "基线"));
    });

    let rows = [
        ("打开", open_p50, open_p99),
        ("保存", save_p50, save_p99),
        ("导出", html_p50, html_p99),
    ];
    println!("\n{:<6} {:>10} {:>10}", "路径", "p50(ms)", "p99(ms)");
    for (name, p50, p99) in rows {
        println!("{name:<6} {p50:>10.1} {p99:>10.1}");
    }

    if gate && scale == "300k" {
        let bad: Vec<String> = rows
            .iter()
            .zip(GATE)
            .filter(|((_, p50, p99), (_, g50, g99))| p50 > g50 || p99 > g99)
            .map(|((name, p50, p99), (_, g50, g99))| {
                format!("{name} p50 {p50:.1}/p99 {p99:.1} ms 超阈值 {g50}/{g99}")
            })
            .collect();
        if bad.is_empty() {
            println!("\n门禁通过");
        } else {
            for line in &bad {
                println!("::error title=latency::{line}");
                eprintln!("{line}");
            }
            std::process::exit(1);
        }
    }
}
