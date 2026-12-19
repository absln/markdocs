//! 基准：百万字文档里，一次编辑/滚动到底花多少时间。
//!
//! 运行：`cargo run --release --example bench`

use std::time::Instant;

use markdocs_core::editor::Editor;
use markdocs_core::layout::{Metrics, layout_block};
use markdocs_core::model::BlockKind;

fn build_source(target_chars: usize) -> String {
    let paras = [
        "Markdown 的好处是把注意力放回文字本身，而不是排版按钮。",
        "这是一段用于压测的**中文正文**，里面混着 `行内代码`、*斜体* 和 ~~删除线~~，用来逼近真实写作。",
        "增量排版的关键不是把每一帧算得更快，而是**每一帧算得更少**。",
        "视口之外的段落完全没有必要参与布局，这句话决定了整个架构。",
        "Here is an English sentence mixed in, because real documents are bilingual.",
    ];
    let mut s = String::with_capacity(target_chars * 4);
    let mut i = 0usize;
    while s.chars().count() < target_chars {
        match i % 23 {
            0 => s.push_str(&format!("## 第 {} 章 标题\n\n", i / 23 + 1)),
            7 => s.push_str("- 列表项一，带 **加粗** 强调\n- 列表项二\n\n"),
            13 => s.push_str("```rust\nfn main() {\n    println!(\"hello markdocs\");\n}\n```\n\n"),
            19 => s.push_str("> 引用一段别人的话，用来测试块级间距。\n\n"),
            _ => {
                s.push_str(paras[i % paras.len()]);
                s.push_str("\n\n");
            }
        }
        i += 1;
    }
    s
}

fn pct(mut v: Vec<f64>, p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let idx = ((v.len() as f64 - 1.0) * p).round() as usize;
    v[idx]
}

fn report(name: &str, mut samples: Vec<f64>) -> f64 {
    let p50 = pct(samples.clone(), 0.5);
    let p95 = pct(std::mem::take(&mut samples), 0.95);
    println!(
        "| {name} | {:.4} ms | {:.4} ms |",
        p50 / 1000.0,
        p95 / 1000.0
    );
    p50
}

fn main() {
    let src = build_source(1_000_000);
    println!("源文档：{} 字符，{} 字节", src.chars().count(), src.len());
    println!();
    println!("| 操作 | P50 | P95 |");
    println!("|---|---|---|");

    // 1. 打开：解析 + 首屏排版
    let t = Instant::now();
    let mut ed = Editor::from_markdown(&src);
    let load = t.elapsed().as_secs_f64() * 1e6;
    println!(
        "| 打开（解析 + 首屏排版） | {:.2} ms | — |（{} 块，先只排首屏，余 {} 块排队）",
        load / 1000.0,
        ed.doc.blocks.len(),
        ed.unlaid_blocks()
    );

    // 1b. 后台补排：每帧 1 ms 预算，看要几帧才补齐
    let t = Instant::now();
    let mut frames = 0usize;
    while ed.warm(markdocs_core::editor::WARM_BUDGET_US) {
        frames += 1;
    }
    let warm_ms = t.elapsed().as_secs_f64() * 1e3;
    println!(
        "| 后台补排全文（1 ms/帧预算） | {:.2} ms | {} 帧 |",
        warm_ms, frames
    );

    ed.viewport_height = 900.0;
    ed.visible();

    // 2. 打字：在视口内的块上连续输入 200 个字符
    let mut samples = Vec::new();
    for i in 0..200 {
        let t = Instant::now();
        ed.insert_text("字");
        ed.visible();
        samples.push(t.elapsed().as_secs_f64() * 1e6);
        if i == 100 {
            ed.backspace();
        }
    }
    let typing_p50 = report("输入一个字符（含视口重建）", samples);

    // 3. 退格
    let mut samples = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        ed.backspace();
        ed.visible();
        samples.push(t.elapsed().as_secs_f64() * 1e6);
    }
    let bs_p50 = report("退格一个字符", samples);

    // 4. 跨块回车
    let mut samples = Vec::new();
    for _ in 0..100 {
        let t = Instant::now();
        ed.enter();
        ed.visible();
        samples.push(t.elapsed().as_secs_f64() * 1e6);
    }
    report("回车切分段落", samples);

    // 5. 滚动：每次滚动 40px，共 400 次，覆盖 4000px 以上
    let mut samples = Vec::new();
    for _ in 0..400 {
        let t = Instant::now();
        ed.scroll_by(40.0);
        ed.visible();
        samples.push(t.elapsed().as_secs_f64() * 1e6);
    }
    report("滚动（新进入视口的块按需排版）", samples);

    // 7. 改宽度（拖窗口）：现在只清缓存 + 排队，不再同步重排全文
    //    注意不能在计时区间里 clone 块表——那 8 ms 是拷贝，不是排版
    let resize = {
        let blocks = &ed.doc.blocks;
        let layout = &mut ed.layout;
        let t = Instant::now();
        layout.set_max_width(600.0, blocks);
        t.elapsed().as_secs_f64() * 1e6
    };
    println!(
        "| 改宽度（拖窗口一帧） | {:.4} ms | — |（排队 {} 块，补排交给 warm）",
        resize / 1000.0,
        ed.layout.pending_count()
    );
    while ed.warm(markdocs_core::editor::WARM_BUDGET_US) {}

    // 8. 对照组：不做缓存，每次全量重排
    let blocks = ed.doc.blocks.clone();
    let metrics = Metrics::default();
    let t = Instant::now();
    for _ in 0..10 {
        let mut acc = 0.0f32;
        for b in &blocks {
            let l = layout_block(b, &metrics, &[]);
            acc += l.height;
        }
        std::hint::black_box(acc);
    }
    let naive = t.elapsed().as_secs_f64() * 1e6 / 10.0;
    println!(
        "| 对照：全量重排一次（不做缓存） | {:.2} ms | — |",
        naive / 1000.0
    );

    println!();
    println!(
        "输入延迟相对全量重排提速 {:.1}×；退格 {:.1}×",
        naive / typing_p50,
        naive / bs_p50
    );
    println!(
        "布局缓存累计只做了 {} 次段落排版（文档共 {} 块）",
        ed.layout.layout_ops,
        ed.doc.blocks.len()
    );
    println!("总高度 {:.0} px", ed.layout.total_height());
    let _ = BlockKind::Paragraph;
}
