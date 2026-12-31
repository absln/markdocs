//! 五种导出产物（单篇 HTML / 打印页 HTML / Word / EPUB / 静态站）的 golden 快照。
//!
//! 导出逻辑一改，这五个文件的哈希就变；要改基准就 `UPDATE_GOLDEN=1 cargo test -p markdocs-core --test export_golden`，
//! 让基准的 diff 和逻辑改动一起被看见。
//!
//! 产物里唯一不可控的是时间戳，靠 `SOURCE_DATE_EPOCH` 钉死（epub 的 `dcterms:modified` 读它）。

use std::path::PathBuf;

use markdocs_core::export::{Book, Target, build_bundle, to_html};

const TINY_PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R',
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, b'I', b'D', b'A', b'T', 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xae,
    0x42, 0x60, 0x82,
];

const SINGLE_MD: &str = "\
# 单篇

正文含 **粗体**、`code`、[链接](https://example.com)，公式 $a^2+b^2$。

| 列一 | 列二 |
| --- | --- |
| 甲 | 乙 |

```rust
fn main() {}
```

- [ ] 待办
- [x] 已办
";

fn sample_book() -> Book {
    let mut book = Book::new("仙坪谷")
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

fn fnv1a(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// 一份产物 → 一行一文件的清单（按路径排序，滚动哈希无关）
fn manifest(files: &[(String, Vec<u8>)]) -> String {
    let mut rows: Vec<String> = files
        .iter()
        .map(|(rel, data)| format!("{rel}\t{:016x}", fnv1a(data)))
        .collect();
    rows.sort();
    rows.join("\n")
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn check(label: &str, files: &[(String, Vec<u8>)]) {
    let got = manifest(files);
    let path = golden_dir().join(format!("{label}.txt"));
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::create_dir_all(golden_dir()).expect("建基准目录");
        std::fs::write(&path, format!("{got}\n")).expect("写基准");
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("缺少基准 {}；先用 UPDATE_GOLDEN=1 生成", path.display()));
    assert_eq!(
        got.trim_end(),
        want.trim_end(),
        "{label} 导出产物已变；确认无误后 UPDATE_GOLDEN=1 更新基准"
    );
}

#[test]
fn golden_exports_match_snapshot() {
    // 可复现构建：EPUB 的 `dcterms:modified` 读它
    unsafe { std::env::set_var("SOURCE_DATE_EPOCH", "1700000000") };

    let doc = markdocs_core::Editor::from_markdown(SINGLE_MD).doc;
    check(
        "html-single",
        &[("index.html".to_string(), to_html(&doc, "单篇").into_bytes())],
    );

    let book = sample_book();
    for (label, target) in [
        ("html-print", Target::Html),
        ("docx", Target::Docx),
        ("epub", Target::Epub),
        ("site", Target::Site),
    ] {
        check(label, &build_bundle(target, &book).files);
    }
}
