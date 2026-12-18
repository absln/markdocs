//! 索引冷启动基准：造 N 篇 md，测「读盘 + parse_entry + build 倒排」的真实耗时。
//!
//! 存在的意义：`IMPLEMENTATION_PLAN.md` 里「1000 篇几十毫秒」是个估计值，
//! 而 25 ms 那个数字是「单文件 100 万字、文件已热」的解析基准，两者不可类比。
//! 冷读 1000 个文件是 IO 密集型，机械盘/网盘目录上会慢一个量级。
//! 先把真实数字量出来，再决定「索引不落盘」这条约定是否成立。
//!
//! 用法：`cargo run --release -q -p markdocs-core --example indexbench [篇数] [每篇字数]`

use std::path::PathBuf;
use std::time::Instant;

use markdocs_core::index::{parse_entry, WorkspaceIndex};

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1000);
    let chars: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(2000);

    let dir: PathBuf = std::env::temp_dir().join(format!("markdocs-indexbench-{n}"));
    if !dir.exists() {
        std::fs::create_dir_all(&dir).expect("建目录");
        let para =
            "中文写作里最烦的是排版自己动。这一段用来模拟正文，包含数字 12345 与英文 Markdown 词。";
        for i in 0..n {
            let mut s = format!("# 第{i}章 标题\n\n");
            let mut len = 0;
            let mut k = 0;
            while len < chars {
                let line = format!("{para}\n");
                len += line.chars().count();
                s.push_str(&line);
                k += 1;
                if k % 5 == 0 {
                    s.push_str(&format!("## 第{i}章 第{k}节\n\n"));
                }
            }
            std::fs::write(dir.join(format!("ch{i:04}.md")), s).expect("写文件");
        }
    }

    // 1) 只读盘
    let t0 = Instant::now();
    let mut texts = Vec::with_capacity(n);
    let mut total = 0usize;
    for i in 0..n {
        let p = dir.join(format!("ch{i:04}.md"));
        if let Ok(s) = std::fs::read_to_string(&p) {
            total += s.len();
            texts.push((p, s));
        }
    }
    let read_ms = t0.elapsed().as_secs_f64() * 1000.0;

    // 2) 解析 + 建条目
    let t1 = Instant::now();
    let entries: Vec<_> = texts.iter().map(|(p, s)| parse_entry(p, s)).collect();
    let parse_ms = t1.elapsed().as_secs_f64() * 1000.0;

    // 3) 建倒排
    let t2 = Instant::now();
    let idx = WorkspaceIndex::build(entries);
    let build_ms = t2.elapsed().as_secs_f64() * 1000.0;

    // 4) 查询
    let t3 = Instant::now();
    let hits = idx.search("排版");
    let search_ms = t3.elapsed().as_secs_f64() * 1000.0;

    println!(
        "篇数 {n}，每篇约 {chars} 字，合计 {:.1} MB",
        total as f64 / 1e6
    );
    println!("  读盘      {read_ms:8.2} ms");
    println!("  解析      {parse_ms:8.2} ms（{} 条）", idx.len());
    println!("  建倒排    {build_ms:8.2} ms");
    println!("  合计      {:8.2} ms", read_ms + parse_ms + build_ms);
    println!("  一次查询  {search_ms:8.3} ms（命中 {}）", hits.len());
    println!();
    if read_ms + parse_ms + build_ms > 300.0 {
        println!(
            "结论：超过 300 ms 红线 → 需要落一份内存快照到 %APPDATA%，启动先读快照再后台校准。"
        );
    } else {
        println!("结论：低于 300 ms，可以每次启动重建、不落盘。");
    }
}
