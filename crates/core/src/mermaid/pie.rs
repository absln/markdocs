//! 饼图：`pie title 标题` + 若干 `"标签" : 数值`。
//!
//! 绘制层所有折线同一个颜色，靠填充分片会糊成一片，所以每片只画轮廓，
//! 具体数值靠右侧图例的百分比读出来。

use crate::layout::Metrics;

use super::{DBox, DGlyph, DShape, measure};

const LINE_RATIO: f32 = 1.45;

#[derive(Debug, PartialEq)]
pub struct Pie {
    pub title: String,
    pub slices: Vec<(String, f32)>,
}

pub fn parse(src: &str) -> Option<Pie> {
    let mut title = String::new();
    let mut slices: Vec<(String, f32)> = Vec::new();
    for (k, line) in src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .enumerate()
    {
        if k == 0 {
            // `pie` / `pie title 某标题` / `pie showData`
            let rest = line.strip_prefix("pie").unwrap_or("").trim();
            let rest = rest.strip_prefix("showData").unwrap_or(rest).trim();
            if let Some(t) = rest.strip_prefix("title") {
                title = t.trim().to_string();
            }
            continue;
        }
        if let Some(t) = line.strip_prefix("title ") {
            title = t.trim().to_string();
            continue;
        }
        let Some((label, value)) = line.split_once(':') else {
            continue;
        };
        let label = label.trim().trim_matches('"').to_string();
        let value = value.trim().trim_end_matches('%').trim();
        if let (false, Ok(v)) = (label.is_empty(), value.parse::<f32>()) {
            if v > 0.0 {
                slices.push((label, v));
            }
        }
    }
    if slices.is_empty() {
        return None;
    }
    Some(Pie { title, slices })
}

pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    Some(layout_pie(&parse(src)?, metrics, size))
}

pub fn layout_pie(p: &Pie, metrics: &Metrics, size: f32) -> DBox {
    let line_h = size * LINE_RATIO;
    let total: f32 = p.slices.iter().map(|s| s.1).sum();
    let r = line_h * 3.0;
    let title_h = if p.title.is_empty() {
        0.0
    } else {
        line_h * 1.7
    };
    let gap = line_h * 1.2;

    // 图例宽度：最宽那条「标签 + 百分比」
    let legend_w = p
        .slices
        .iter()
        .map(|(label, v)| {
            measure(metrics, size, label)
                + line_h * 1.15
                + measure(metrics, size * 0.9, &pct(*v, total))
        })
        .fold(0.0f32, f32::max);

    let w = r * 2.0 + gap + legend_w;
    let legend_h = p.slices.len() as f32 * line_h * 1.15;
    let h = title_h + (r * 2.0).max(legend_h) + line_h * 0.3;

    let mut out = DBox {
        w,
        h,
        shapes: Vec::new(),
        glyphs: Vec::new(),
    };
    if !p.title.is_empty() {
        let tw = measure(metrics, size * 1.1, &p.title);
        out.glyphs.push(DGlyph {
            x: (w - tw) * 0.5,
            y: title_h - line_h * 0.35,
            text: p.title.clone(),
            size: size * 1.1,
            bold: true,
        });
    }

    // 扇形：圆心 → 弧，一片一个闭合轮廓，隔片用虚线区分
    let (cx, cy) = (r, title_h + r);
    let mut a0 = -std::f32::consts::FRAC_PI_2;
    for (i, (_, v)) in p.slices.iter().enumerate() {
        let a1 = a0 + v / total * std::f32::consts::TAU;
        let steps = (((a1 - a0) / std::f32::consts::TAU) * 48.0).ceil().max(2.0) as usize;
        let mut pts = vec![(cx, cy)];
        for k in 0..=steps {
            let t = a0 + (a1 - a0) * k as f32 / steps as f32;
            pts.push((cx + r * t.cos(), cy + r * t.sin()));
        }
        out.shapes.push(DShape {
            pts,
            closed: true,
            dashed: i % 2 == 1,
            thick: false,
            fill: false,
        });
        a0 = a1;
    }

    // 图例：小方框 + 标签 + 百分比
    let lx = r * 2.0 + gap;
    let box_s = line_h * 0.72;
    let mut ly = title_h + line_h * 0.3;
    for (label, v) in &p.slices {
        out.shapes.push(DShape {
            pts: vec![
                (lx, ly),
                (lx + box_s, ly),
                (lx + box_s, ly + box_s),
                (lx, ly + box_s),
            ],
            closed: true,
            dashed: false,
            thick: false,
            fill: false,
        });
        out.glyphs.push(DGlyph {
            x: lx + box_s + line_h * 0.4,
            y: ly + box_s * 0.86,
            text: label.clone(),
            size,
            bold: false,
        });
        let text = pct(*v, total);
        let pw = measure(metrics, size * 0.9, &text);
        out.glyphs.push(DGlyph {
            x: lx + legend_w - pw,
            y: ly + box_s * 0.86,
            text,
            size: size * 0.9,
            bold: false,
        });
        ly += line_h * 1.15;
    }
    out
}

fn pct(v: f32, total: f32) -> String {
    format!("{:.0}%", v / total * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Metrics {
        Metrics::default().with_measure(|_| 10.0)
    }

    #[test]
    fn parses_title_and_slices() {
        let p = parse("pie title 流量构成\n  \"搜索\" : 42.5\n  \"直达\" : 30\n  \"其它\" : 27.5")
            .unwrap();
        assert_eq!(p.title, "流量构成");
        assert_eq!(p.slices.len(), 3);
        assert_eq!(p.slices[0], ("搜索".to_string(), 42.5));
    }

    #[test]
    fn title_on_head_line() {
        let p = parse("pie title 只有标题\n\"A\" : 1").unwrap();
        assert_eq!(p.title, "只有标题");
    }

    #[test]
    fn one_closed_shape_per_slice_plus_legend_boxes() {
        let p = parse("pie\n\"A\" : 1\n\"B\" : 1").unwrap();
        let b = layout_pie(&p, &m(), 16.0);
        let closed = b.shapes.iter().filter(|s| s.closed).count();
        assert_eq!(closed, 4); // 2 片 + 2 个图例方框
        assert!(b.w > b.h * 0.5);
    }
}
