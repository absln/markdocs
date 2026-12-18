//! 解析缓存的实测：同一份大文件，「重解析」vs「命中缓存」差多少。
//!
//! 用法：`cargo run --release -q -p markdocs-core --example cachebench -- <file.md>`
//!
//! 三次测量都含 `Editor::new` 的排版，所以**差值**才是解析省下来的时间。
//! 文件必须先存在：缓存键要文件大小和 mtime，纯字符串没有身份。

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// 和 `bench.rs` 同一套写法（标题 / 列表 / 围栏 / 引用 / 正文混排），
/// 只是这里要落到磁盘上给缓存当输入。
fn big_source(target_chars: usize) -> String {
    let paras = [
        "Markdown 的好处是把注意力放回文字本身，而不是排版按钮。",
        "这是一段用于压测的**中文正文**，里面混着 `行内代码`、*斜体* 和 ~~删除线~~。",
        "增量排版的关键不是把每一帧算得更快，而是**每一帧算得更少**。",
    ];
    let mut s = String::new();
    let mut i = 0usize;
    while s.chars().count() < target_chars {
        match i % 17 {
            0 => s.push_str(&format!("## 第 {} 章 标题\n\n", i / 17 + 1)),
            5 => s.push_str("- 列表项一，带 **加粗** 强调\n- 列表项二\n\n"),
            11 => s.push_str("```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n\n"),
            _ => {
                s.push_str(paras[i % paras.len()]);
                s.push_str("\n\n");
            }
        }
        i += 1;
    }
    s
}

fn main() {
    // 不给参数就自己造一份百万字文档，落盘到 target/ 下（缓存键需要真实文件）
    let path = match std::env::args().nth(1) {
        Some(p) => p,
        None => {
            let p = std::path::PathBuf::from("target/cachebench.md");
            if !p.exists() {
                std::fs::write(&p, big_source(1_000_000)).expect("写临时文件失败");
            }
            p.display().to_string()
        }
    };
    let src = std::fs::read_to_string(&path).expect("读不到文件");
    let p = std::path::PathBuf::from(&path);
    println!(
        "文件：{path}（{} 字符，{:.1} KB）",
        src.chars().count(),
        src.len() as f64 / 1024.0
    );

    // 先跑一遍把系统文件缓存和字体测量都焐热，否则第一次的数会被 IO 拉长
    let _ = markdocs_core::Editor::from_markdown(&src);

    let t = std::time::Instant::now();
    let a = markdocs_core::Editor::from_markdown(&src);
    println!(
        "直接解析（无缓存）    : {:8.2} ms  {} 块",
        ms(t.elapsed()),
        a.doc.blocks.len()
    );

    markdocs_core::cache::global().lock().unwrap().clear();
    let t = std::time::Instant::now();
    let b = markdocs_core::Editor::from_file(&src, &p);
    println!("首次打开（解析+入缓存）: {:8.2} ms", ms(t.elapsed()));

    let t = std::time::Instant::now();
    let c = markdocs_core::Editor::from_file(&src, &p);
    println!("二次打开（命中缓存）  : {:8.2} ms", ms(t.elapsed()));

    let (hits, misses) = markdocs_core::cache::global().lock().unwrap().stats();
    println!("缓存统计：命中 {hits} 次 / 未命中 {misses} 次");
    assert_eq!(
        b.doc.blocks.len(),
        c.doc.blocks.len(),
        "缓存命中后块数必须一致"
    );
}
