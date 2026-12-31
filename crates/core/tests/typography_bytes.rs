//! 排版微调（盘古之白 / 标点挤压 / 行首行尾禁则）的字节级快照。
//!
//! 三组规则的参数一动，这里的行宽与断点就会变；改参数要顺手 `UPDATE_GOLDEN=1` 更新这份基准，
//! 让「排版变了」在 diff 里显式被看见，而不是靠肉眼发现某一行突然短了一格。
//!
//! 宽度按 0.01px 取整后比较：跨平台浮点末位差异不该让快照红，真正的排版变化会动到百位以上。

use std::path::PathBuf;

use markdocs_core::inline;
use markdocs_core::layout::{Metrics, layout_block};
use markdocs_core::model::{Block, BlockKind};

const TEXT: &str = "\
MarkDocs 编辑器在 2026 年支持中文排版：中文与 Latin 混排时自动留白，\
标点「，。、；：」会后挤，行首不放「，。）》」这类收尾符，行尾不留「（『《」这类开启符。\
测试一段足够长的文字来触发折行，再补一句 English words mixed with 汉字 and 数字 12345，\
最后用 `code span` 与 **粗体 English** 收尾。";

const WIDTHS: [f32; 3] = [180.0, 260.0, 420.0];

fn cents(v: f32) -> i64 {
    (v as f64 * 100.0).round() as i64
}

fn snapshot(pangu: bool, punct: bool) -> String {
    let inl = inline::parse(TEXT);
    let mut b = Block::new(1, BlockKind::Paragraph, inl.text);
    b.runs = inl.runs;

    let mut out = format!("pangu={pangu} punct={punct}\n");
    for width in WIDTHS {
        let m = Metrics {
            max_width: width,
            pangu,
            punct,
            ..Default::default()
        };
        let l = layout_block(&b, &m, &[]);
        out.push_str(&format!("== w={} h={}\n", width as i64, cents(l.height)));
        for (i, line) in l.lines.iter().enumerate() {
            out.push_str(&format!(
                "L{i} w={} {}..{} {}\n",
                cents(line.width),
                line.start,
                line.end,
                &b.text[line.start..line.end]
            ));
        }
    }
    out
}

fn check(label: &str, got: String) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/typography");
    let path = dir.join(format!("{label}.txt"));
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::create_dir_all(&dir).expect("建基准目录");
        std::fs::write(&path, &got).expect("写基准");
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("缺少基准 {}；先用 UPDATE_GOLDEN=1 生成", path.display()));
    assert_eq!(
        got, want,
        "{label} 排版断点已变；确认无误后 UPDATE_GOLDEN=1 更新基准"
    );
}

#[test]
fn typography_layout_matches_snapshot() {
    check("default", snapshot(true, true));
    check("no-pangu", snapshot(false, true));
    check("no-punct", snapshot(true, false));
    check("plain", snapshot(false, false));
}
