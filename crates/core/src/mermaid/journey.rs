//! 用户旅程图：`section` 分段、任务点按满意度 1–5 上下摆，点与点之间虚线相连。

use super::{DBox, DGlyph, DShape, Metrics, measure};

const LINE_RATIO: f32 = 1.45;
const BAND_RATIO: f32 = 2.1;
const ACTOR_RATIO: f32 = 1.9;

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub name: String,
    pub score: f32,
    pub actor: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub name: String,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Journey {
    pub title: String,
    pub sections: Vec<Section>,
}

pub fn parse(src: &str) -> Option<Journey> {
    let mut j = Journey::default();
    for (k, line) in src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .enumerate()
    {
        if k == 0 {
            continue;
        }
        if let Some(t) = line.strip_prefix("title ") {
            j.title = t.trim().to_string();
            continue;
        }
        if let Some(s) = line.strip_prefix("section ") {
            j.sections.push(Section {
                name: s.trim().to_string(),
                tasks: Vec::new(),
            });
            continue;
        }
        // `任务名: 分数: 参与者`，参与者可省
        let mut parts = line.splitn(3, ':');
        let name = parts.next().unwrap_or("").trim();
        let score = parts
            .next()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .unwrap_or(3.0);
        let actor = parts.next().unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        if j.sections.is_empty() {
            j.sections.push(Section {
                name: String::new(),
                tasks: Vec::new(),
            });
        }
        let task = Task {
            name: name.to_string(),
            score: score.clamp(1.0, 5.0),
            actor: actor.to_string(),
        };
        j.sections.last_mut().unwrap().tasks.push(task);
    }
    let total: usize = j.sections.iter().map(|s| s.tasks.len()).sum();
    (total > 0).then_some(j)
}

pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    Some(layout_journey(&parse(src)?, metrics, size))
}

pub fn layout_journey(j: &Journey, metrics: &Metrics, size: f32) -> DBox {
    let line_h = size.max(8.0) * LINE_RATIO;
    let pad = line_h * 0.7;
    let band_h = line_h * BAND_RATIO;
    let actor_h = line_h * ACTOR_RATIO;
    let rack_h = line_h * 2.1 * 4.0;
    let title_h = if j.title.is_empty() {
        0.0
    } else {
        line_h * 1.9
    };

    let tasks: Vec<&Task> = j.sections.iter().flat_map(|s| s.tasks.iter()).collect();
    let n = tasks.len() as f32;
    let label_w = tasks
        .iter()
        .map(|t| measure(metrics, size, &t.name))
        .fold(0.0f32, f32::max)
        + pad * 2.0;
    let col_w = label_w.max(line_h * 4.2);
    let w = pad * 2.0 + col_w * n;
    let h = title_h + band_h + actor_h + rack_h + pad * 2.0 + line_h;

    let y0 = title_h;
    let rack_top = y0 + band_h + actor_h;
    let rack_bot = rack_top + rack_h;
    // 满意度 5 在顶、1 在底
    let y_of = |score: f32| rack_top + (5.0 - score) / 4.0 * rack_h;

    let mut out = DBox {
        w,
        h,
        shapes: Vec::new(),
        glyphs: Vec::new(),
    };

    if !j.title.is_empty() {
        out.glyphs.push(DGlyph {
            x: pad,
            y: line_h * 1.25,
            text: j.title.clone(),
            size,
            bold: true,
        });
    }

    // 满意度刻度：5..1 的横向虚线，右侧标数字
    for s in [5, 4, 3, 2, 1] {
        let y = y_of(s as f32);
        out.shapes.push(DShape {
            pts: vec![(pad, y), (w - pad, y)],
            closed: false,
            dashed: true,
            thick: false,
            fill: false,
        });
        out.glyphs.push(DGlyph {
            x: w - pad * 0.4,
            y: y + line_h * 0.35,
            text: s.to_string(),
            size: size * 0.8,
            bold: false,
        });
    }

    let band_y = y0 + band_h * 0.62;
    let actor_y = y0 + band_h + actor_h * 0.8;
    let dot_r = size * 0.26;
    let mut col = 0usize;
    let mut prev: Option<(f32, f32)> = None;

    for (si, sec) in j.sections.iter().enumerate() {
        let start_col = col;
        if !sec.name.is_empty() {
            let x = pad + col_w * start_col as f32 + pad * 0.4;
            out.glyphs.push(DGlyph {
                x,
                y: band_y,
                text: sec.name.clone(),
                size: size * 0.95,
                bold: true,
            });
        }
        for t in &sec.tasks {
            let cx = pad + col_w * (col as f32 + 0.5);
            let cy = y_of(t.score);
            out.shapes.push(DShape {
                pts: circle(cx, cy, dot_r),
                closed: true,
                dashed: false,
                thick: false,
                fill: true,
            });
            out.glyphs.push(DGlyph {
                x: cx - measure(metrics, size, &t.name) / 2.0,
                y: cy - dot_r - size * 0.35,
                text: t.name.clone(),
                size,
                bold: false,
            });
            if !t.actor.is_empty() {
                out.glyphs.push(DGlyph {
                    x: cx - measure(metrics, size * 0.8, &t.actor) / 2.0,
                    y: actor_y,
                    text: t.actor.clone(),
                    size: size * 0.8,
                    bold: false,
                });
            }
            if let Some((px, py)) = prev {
                out.shapes.push(DShape {
                    pts: vec![(px, py), (cx, cy)],
                    closed: false,
                    dashed: true,
                    thick: false,
                    fill: false,
                });
            }
            prev = Some((cx, cy));
            col += 1;
        }
        let end_col = col;
        if end_col > start_col {
            let x0 = pad + col_w * start_col as f32;
            let x1 = pad + col_w * end_col as f32;
            // 分段下划线
            out.shapes.push(DShape {
                pts: vec![
                    (x0 + pad * 0.2, band_y + line_h * 0.6),
                    (x1 - pad * 0.2, band_y + line_h * 0.6),
                ],
                closed: false,
                dashed: false,
                thick: true,
                fill: false,
            });
            // 段与段之间的竖向分隔虚线
            if si + 1 < j.sections.len() {
                out.shapes.push(DShape {
                    pts: vec![(x1, y0 + band_h * 0.4), (x1, rack_bot)],
                    closed: false,
                    dashed: true,
                    thick: false,
                    fill: false,
                });
            }
        }
        // 分段之间不连虚线
        prev = None;
    }

    out
}

fn circle(cx: f32, cy: f32, r: f32) -> Vec<(f32, f32)> {
    (0..12)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / 12.0;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Metrics;

    fn m() -> Metrics {
        Metrics::default()
    }

    #[test]
    fn score_decides_vertical_position() {
        let src = "journey\n  title 上班\n  section 早上\n    起不来: 1: 我\n    到公司: 5: 我\n";
        let b = layout(src, &m(), 15.0).unwrap();
        let y_of = |t: &str| b.glyphs.iter().find(|g| g.text == t).unwrap().y;
        assert!(y_of("到公司") < y_of("起不来"), "满意度高的点要在上面");
        assert_eq!(
            b.glyphs.iter().filter(|g| g.bold).count(),
            2,
            "标题与分段名加粗"
        );
    }

    #[test]
    fn tasks_advance_horizontally_and_dots_are_filled() {
        let src = "journey\n  section a\n    一: 3\n  section b\n    二: 4\n";
        let b = layout(src, &m(), 15.0).unwrap();
        let x1 = b.glyphs.iter().find(|g| g.text == "一").unwrap().x;
        let x2 = b.glyphs.iter().find(|g| g.text == "二").unwrap().x;
        assert!(x2 > x1, "任务按顺序从左到右");
        assert!(
            b.shapes.iter().any(|s| s.fill && s.closed),
            "任务点要实心圆"
        );
    }
}
