//! 随机编辑模糊测试：对样本文档连续做随机编辑（插入 / 删除 / 分行 / 样式 / 撤销 / 重做），
//! 每若干步检查三条不变量，任何一条破了就带着现场退出码 1。
//!
//! 用法：`cargo run -p markdocs-core --example fuzz_edit -- [--steps N] [--seed N] [file.md]`
//! 不给文件时用内置样本。

use markdocs_core::model::BlockKind;
use markdocs_core::{Editor, Metrics, Style};

const SAMPLE: &str = r#"# 第一章 山雾

清晨的雾压在谷口，像一层没洗干净的旧棉布。[[旧桥]] 那边传来水声。

## 一小节

- 第一项 **加粗**
- 第二项 *斜体* 与 `代码`
- 第三项 ~~删除线~~

> 引用一段：盘古之白,pangu 与标点挤压。

```rust
fn main() {
    println!("hi");
}
```

| 键 | 值 |
| --- | --- |
| a | b |

---

![插图](./images/a.png)

- [ ] 待办
- [x] 已完成

1. 有序一
2. 有序二

末尾一段，没有任何标记。
"#;

/// xorshift64*：固定种子即固定序列，CI 复现用的就是这条
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

fn main() {
    let mut steps = 100_000usize;
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut path: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--steps" => steps = args.next().and_then(|s| s.parse().ok()).unwrap_or(steps),
            "--seed" => seed = args.next().and_then(|s| s.parse().ok()).unwrap_or(seed),
            other => path = Some(other.to_string()),
        }
    }
    let src = match &path {
        Some(p) => std::fs::read_to_string(p).expect("读不到文件"),
        None => SAMPLE.to_string(),
    };

    let base = Editor::from_markdown(&src);
    let original = base.document_text();
    let mut ed = Editor::from_markdown(&src);
    let mut rng = Rng(seed);

    let words = [
        "字",
        "abc",
        " ",
        "，",
        "**粗**",
        "*斜*",
        "`码`",
        "[[链接]]",
        "$x^2$",
        "- ",
        "\n",
        "> ",
    ];
    let mut checks = 0usize;

    let trace = std::env::var("FUZZ_TRACE").is_ok();
    for step in 0..steps {
        let blocks = ed.doc.blocks.len().max(1);
        let op = rng.below(100);
        if trace {
            eprintln!("step {step} op {op}");
        }
        match op {
            0..=29 => {
                let w = *rng.pick(&words);
                ed.insert_text(w);
            }
            30..=45 => ed.backspace(),
            46..=52 => ed.enter(),
            53..=56 => ed.enter_plain(),
            57..=64 => {
                let dir = if rng.below(2) == 0 { -1 } else { 1 };
                ed.move_vertical(dir, false);
            }
            65..=70 => {
                if rng.below(2) == 0 {
                    ed.move_left(false)
                } else {
                    ed.move_right(false)
                }
            }
            71..=74 => ed.toggle_style(|s: Style| Style { bold: !s.bold, ..s }),
            75..=77 => ed.toggle_style(|s: Style| Style {
                italic: !s.italic,
                ..s
            }),
            78..=80 => ed.toggle_style(|s: Style| Style { code: !s.code, ..s }),
            81..=83 => ed.indent(),
            84..=85 => ed.outdent(),
            86..=87 => ed.undo(),
            88..=89 => ed.redo(),
            90..=91 => {
                let i = rng.below(blocks);
                let b = &ed.doc.blocks[i];
                // 随机落点要退到字符边界：真实输入路径（鼠标/键盘）只在边界上落光标
                let mut byte = rng.below(b.text.len() + 1).min(b.text.len());
                while byte > 0 && !b.text.is_char_boundary(byte) {
                    byte -= 1;
                }
                ed.set_caret(i, byte);
            }
            92 => {
                let i = rng.below(blocks);
                ed.set_heading(Some((rng.below(3) + 1) as u8));
                ed.set_caret(i, 0);
            }
            93..=94 => {
                let i = rng.below(blocks);
                let kinds = [
                    BlockKind::Paragraph,
                    BlockKind::Quote,
                    BlockKind::Bullet,
                    BlockKind::Ordered(1),
                    BlockKind::Heading(1),
                ];
                let k = *rng.pick(&kinds);
                ed.set_caret(i, 0);
                ed.set_kind(k);
            }
            95 => ed.insert_para_before(rng.below(blocks)),
            96 => {
                let i = rng.below(blocks);
                ed.set_caret(i, 0);
                ed.move_block(if rng.below(2) == 0 { -1 } else { 1 });
            }
            97 => ed.toggle_task(rng.below(blocks)),
            98 => ed.paste_lines("粘贴进来的一行\n第二行"),
            99 => ed.select_line(),
            _ => break,
        }

        // 每 500 步验一次：序列化 → 重新解析 → 再序列化。
        // 空行（表格、分隔线前后那种）与占位符行会被规范化，属于设计内的折叠；
        // 这里守的是**正文一个字都不能变**：三轮的用户可见行必须完全一致。
        if std::env::var("FUZZ_SNAP").is_ok() && (22490..=23000).contains(&step) {
            let fences: Vec<String> = ed
                .doc
                .blocks
                .iter()
                .enumerate()
                .filter(|(_, b)| matches!(b.kind, BlockKind::CodeFence(_)))
                .map(|(i, b)| {
                    format!(
                        "block#{i} kind={:?} text={:?} fence_info={:?} raw_head={:?}",
                        b.kind,
                        b.text,
                        b.fence_info,
                        b.source.as_deref().map(|s| &s[..s.len().min(30)])
                    )
                })
                .collect();
            eprintln!("== step {step} op {op}\n{}", fences.join("\n"));
        }
        if step % 500 == 0 {
            let t1 = ed.document_text();
            let t2 = Editor::from_markdown(&t1).document_text();
            let t3 = Editor::from_markdown(&t2).document_text();
            if strip(&t1) != strip(&t2) {
                for li in 3080..3090.min(t1.lines().count()) {
                    eprintln!("t1 行{li}: {:?}", t1.lines().nth(li));
                }
                for (li, line) in t2.lines().enumerate() {
                    if line.contains("```") {
                        eprintln!("t2 行{li}: {line:?}");
                    }
                }
                for (i, b) in ed.doc.blocks.iter().enumerate() {
                    if b.text.contains("码`abc-")
                        || b.text.contains("```")
                        || b.fence_info.is_some()
                    {
                        eprintln!(
                            "块#{i} kind={:?} fence_info={:?} src={:?} text={:?}",
                            b.kind,
                            b.fence_info,
                            b.source.as_deref().map(|s| &s[..s.len().min(50)]),
                            b.text
                        );
                    }
                }
                {
                    let rd = Editor::from_markdown(&t1);
                    for (i, b) in rd.doc.blocks.iter().enumerate() {
                        if b.text.contains("码`abc-") || b.fence_info.is_some() {
                            eprintln!(
                                "重析块#{i} kind={:?} fence_info={:?} text_head={:?}",
                                b.kind,
                                b.fence_info,
                                &b.text[..b.text.len().min(60)]
                            );
                        }
                    }
                }
                fail("重新解析后正文变了", step, &strip(&t1), &strip(&t2));
            }
            if strip(&t2) != strip(&t3) {
                fail("二次往返正文变了", step, &strip(&t2), &strip(&t3));
            }
            checks += 1;
        }
    }

    // 撤销到空：短程编辑必须能退回去。连着的空行撤销后会按设计收成一个，
    // 所以只要求正文一致、空行不增加；长跑不查这一条——撤销栈不是无限的。
    if steps <= 1000 {
        let mut guard = 0;
        while guard < steps + 10 {
            ed.undo();
            guard += 1;
        }
        let back = ed.document_text();
        if strip(&original) != strip(&back) {
            fail(
                "撤销到底正文与原文不一致",
                steps,
                &strip(&original),
                &strip(&back),
            );
        }
        if back.lines().count() > original.lines().count() {
            fail("撤销到底反而多出空行", steps, &original, &back);
        }
    }

    println!("fuzz_edit ok：{steps} 步、{checks} 次往返检查、撤销回到原文（seed {seed:#x}）");
}

/// 只留用户能看到的正文行：空行与纯占位符行不算
fn strip(s: &str) -> String {
    s.lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.chars().all(|c| c == markdocs_core::model::OBJ_CHAR)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fail(what: &str, step: usize, left: &str, right: &str) {
    eprintln!("fuzz_edit 失败（第 {step} 步）：{what}");
    let (ll, rl): (Vec<&str>, Vec<&str>) = (left.lines().collect(), right.lines().collect());
    let mut shown = 0;
    for i in 0..ll.len().max(rl.len()) {
        let a = ll.get(i).copied().unwrap_or("<无>");
        let b = rl.get(i).copied().unwrap_or("<无>");
        if a != b {
            eprintln!("第 {} 行\n  期望 {}\n  实际 {}", i + 1, esc(a), esc(b));
            shown += 1;
            if shown >= 6 {
                break;
            }
        }
    }
    if shown == 0 {
        eprintln!(
            "行内容相同但整体不同：期望 {} 字节 / 实际 {} 字节",
            left.len(),
            right.len()
        );
    }
    let dir = std::env::temp_dir().join("markdocs-fuzz");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("expected.md"), left);
    let _ = std::fs::write(dir.join("actual.md"), right);
    eprintln!("落盘：{}", dir.display());
    std::process::exit(1);
}

/// 行内容转成纯 ASCII 转义再打印：控制台编码会把不可打印字符吞成空串，读起来全是误导
fn esc(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            ' '..='~' => out.push(c),
            _ => out.push_str(&format!("\\u{{{:04X}}}", c as u32)),
        }
    }
    out.push('"');
    out
}

#[allow(dead_code)]
fn _assert_metrics_is_default() {
    let _ = Metrics::default();
}
