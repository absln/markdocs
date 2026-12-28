//! Mermaid 的一个子集：流程图、时序图、类图、甘特图、饼图。
//!
//! 和 `math.rs` 一样不引任何外部渲染器——不跑 Node、不调 `mmdc`、不拼 SVG 字符串。
//! 解析与排版都是纯函数，于是排版进核心库、可以单测；视图层只管把折线和字画出去，
//! 不认图种。

mod class;
mod er;
mod flow;
mod gantt;
mod journey;
mod mindmap;
mod pie;
mod seq;
mod state;

use crate::layout::Metrics;

pub use flow::{Dir, Edge, Graph, Node, Shape};

/// 一段折线；`closed` 为真时首尾相连（矩形、菱形、箭头的三角）
#[derive(Clone, Debug, PartialEq)]
pub struct DShape {
    pub pts: Vec<(f32, f32)>,
    pub closed: bool,
    pub dashed: bool,
    /// 粗线（`==>` 用）
    pub thick: bool,
    /// 实心填充（只有箭头三角用；节点和边都是描边）
    pub fill: bool,
}

/// 一段文字，`y` 是基线
#[derive(Clone, Debug, PartialEq)]
pub struct DGlyph {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub size: f32,
    pub bold: bool,
}

/// 整张图的排版结果。坐标系是「块内左上角为原点、y 向下」，
/// 和 `math.rs` 的基线坐标系不同——图里全是矩形和折线，顶部坐标更顺手。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DBox {
    pub w: f32,
    pub h: f32,
    pub shapes: Vec<DShape>,
    pub glyphs: Vec<DGlyph>,
}

/// 按图头分派。认不出的图种返回 `None`，调用方退回显示源码。
pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    let head = src
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("%%"))?;
    match head
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .trim_end_matches(';')
    {
        "sequencediagram" => seq::layout(src, metrics, size),
        "classdiagram" => class::layout(src, metrics, size),
        "statediagram" | "statediagram-v2" => state::layout(src, metrics, size),
        "erdiagram" => er::layout(src, metrics, size),
        "gantt" => gantt::layout(src, metrics, size),
        "mindmap" => mindmap::layout(src, metrics, size),
        "journey" => journey::layout(src, metrics, size),
        "pie" => pie::layout(src, metrics, size),
        _ => flow::layout(src, metrics, size),
    }
}

/// 按字符宽度量一行（各图种共用的度量口径）
fn measure(metrics: &Metrics, size: f32, s: &str) -> f32 {
    let scale = size / metrics.font_size.max(1.0);
    s.chars()
        .map(|c| metrics.char_width(c, crate::model::Style::PLAIN, scale))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatches_every_supported_kind() {
        let m = Metrics::default().with_measure(|_| 10.0);
        let cases = [
            "pie title 标题\n\"A\" : 1",
            "gantt\n 甲 : 2024-01-01, 2d",
            "sequenceDiagram\n A->>B: hi",
            "classDiagram\n A <|-- B",
            "stateDiagram-v2\n A --> B",
            "erDiagram\n A ||--o{ B : has",
            "graph TD\n A --> B",
            "flowchart LR\n A --> B",
        ];
        for src in cases {
            assert!(layout(src, &m, 16.0).is_some(), "没认出：{src}");
        }
        assert!(layout("not a diagram", &m, 16.0).is_none());
    }
}
