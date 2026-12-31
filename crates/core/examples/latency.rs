//! 延迟基准与门禁：打开（解析+组装）/ 保存（序列化）/ 导出（HTML）三条热路径的 p50–p99，
//! 以及按键到帧内容就绪的端到端 p50–p99（G4）。
//!
//! 跑法：
//!   cargo run -p markdocs-core --release --example latency              # 30k 字符档，出表
//!   cargo run -p markdocs-core --release --example latency -- --scale 1g
//!   cargo run -p markdocs-core --release --example latency -- --gate     # CI 用，超阈值退出 1
//!
//! 门禁只认 300k 档：CI runner 的机器性能不固定，阈值按稳态坏值 × 2 收紧拦异常退化（G4）。

use std::hint::black_box;
use std::time::Instant;

use markdocs_core::editor::{Caret, Editor};
use markdocs_core::export;
use markdocs_core::inline::{parse_document, serialize_document};
use markdocs_core::layout::Metrics;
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
/// 本机（i7-12700）连跑稳态：打开 6.6–9.5 / 保存 0.3–0.5 / 导出 2.6–3.1，
/// p99 偶发抖到 14.5。阈值按「稳态坏值 × 2」收紧（G4）：打开 20/30、保存 1.0/1.2、
/// 导出 6.0/8.0——比旧的 30/80 收掉三分之一到六成，仍给 CI runner 留出波动余量，
/// 能拦住 3 倍级的路径退化。
const GATE: [(&str, f64, f64); 3] = [("打开", 20.0, 30.0), ("保存", 1.0, 1.2), ("导出", 6.0, 8.0)];

/// 按键档的门禁阈值（毫秒）：实测 p50 0.008 / p99 ≤0.05，亚毫秒路径按绝对值
/// 定 2 倍会被计时噪声吞掉；这里按「退化到全量重排（打开 ~7 ms）的十分之一」设阈，
/// 拦得住「按键触发全量重解析」一类真退化。
const KEYS_GATE: (f64, f64) = (0.5, 1.0);

/// 按键到帧内容就绪：每个按键测「`insert_text`（内核编辑 + 排版失效）+
/// `warm_until`（把可视区排版补齐）」，与 `draw.rs` prepaint 的生产调用一致。
/// GPU 光栅化由 vsync 定界（一帧 ≤16 ms），对所有编辑器等价，不计入本口径；
/// 口径说明在 `docs/BENCHMARK.md`。
fn sample_keys(doc: Document, keys: usize) -> (f64, f64) {
    let mut editor = Editor::new(doc, Metrics::default());
    let mid = editor.doc.blocks.len() / 2;
    if let Some(b) = editor.doc.blocks.get(mid) {
        let byte = b.text.len().min(b.text.len() / 2);
        editor.caret = Caret { block: mid, byte };
    }
    // 滚动位置停在中段：视口覆盖打字处，与真实「翻到中间写」一致
    editor.scroll = (editor.layout.y_of(mid) - 200.0).max(0.0);
    let warm = |e: &mut Editor| {
        let until = e.scroll + e.viewport_height;
        e.layout.warm_until(&e.doc.blocks, until);
    };
    warm(&mut editor);

    let mut ms: Vec<f64> = Vec::with_capacity(keys);
    for i in 0..keys {
        // 大多是普通中文输入；每 40 键插一次换行（拆段落是单键里最贵的路径）
        let ch = if i % 40 == 39 {
            "\n"
        } else if i % 7 == 3 {
            "a"
        } else {
            "字"
        };
        let t = Instant::now();
        editor.insert_text(ch);
        warm(&mut editor);
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| ms[((ms.len() as f64 - 1.0) * q).round() as usize];
    (at(0.5), at(0.99))
}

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

    // 按键到帧内容就绪（G4）：同一档语料，生产同路径，见 sample_keys 注释
    let (keys_p50, keys_p99) = if target <= 1_000_000 {
        sample_keys(to_doc(&src), 500)
    } else {
        (0.0, 0.0)
    };

    let rows = [
        ("打开", open_p50, open_p99),
        ("保存", save_p50, save_p99),
        ("导出", html_p50, html_p99),
    ];
    println!("\n{:<6} {:>10} {:>10}", "路径", "p50(ms)", "p99(ms)");
    for (name, p50, p99) in rows {
        println!("{name:<6} {p50:>10.1} {p99:>10.1}");
    }
    // 按键路径是亚毫秒级（增量编辑只重排当前段），单独 3 位小数才看得见
    println!("{:<6} {:>10.3} {:>10.3}", "按键", keys_p50, keys_p99);

    if gate && scale == "300k" {
        let mut bad: Vec<String> = rows
            .iter()
            .zip(GATE)
            .filter(|((_, p50, p99), (_, g50, g99))| p50 > g50 || p99 > g99)
            .map(|((name, p50, p99), (_, g50, g99))| {
                format!("{name} p50 {p50:.1}/p99 {p99:.1} ms 超阈值 {g50}/{g99}")
            })
            .collect();
        if keys_p50 > KEYS_GATE.0 || keys_p99 > KEYS_GATE.1 {
            bad.push(format!(
                "按键 p50 {keys_p50:.3}/p99 {keys_p99:.3} ms 超阈值 {}/{}",
                KEYS_GATE.0, KEYS_GATE.1
            ));
        }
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
