//! 甘特图：`gantt` + `title` / `dateFormat` / `section` / `任务 :id, 起始, 时长`。
//!
//! 只到「天」粒度，不引 chrono：民用历换算到天数用 `days_from_civil`，
//! 反过来 `civil_from_days` 给刻度标日期。分辨率低于一天的时长按 1 天算。

use std::collections::HashMap;

use crate::layout::Metrics;

use super::{DBox, DGlyph, DShape, measure};

const LINE_RATIO: f32 = 1.45;
const ROW_RATIO: f32 = 1.9;

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub name: String,
    pub start: i32,
    pub days: i32,
    pub milestone: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub name: String,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gantt {
    pub title: String,
    pub sections: Vec<Section>,
}

pub fn parse(src: &str) -> Option<Gantt> {
    let mut g = Gantt::default();
    let mut ids: HashMap<String, (i32, i32)> = HashMap::new();
    let mut cursor = 0i32;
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
            g.title = t.trim().to_string();
            continue;
        }
        if let Some(s) = line.strip_prefix("section ") {
            g.sections.push(Section {
                name: s.trim().to_string(),
                tasks: Vec::new(),
            });
            continue;
        }
        // 这些是装饰性配置行，跳过
        if [
            "dateFormat",
            "axisFormat",
            "excludes",
            "todayMarker",
            "tickInterval",
            "weekday",
        ]
        .iter()
        .any(|p| line.starts_with(p))
        {
            continue;
        }
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_string();
        if name.is_empty() {
            continue;
        }

        let mut start: Option<i32> = None;
        let mut days: Option<i32> = None;
        let mut milestone = false;
        let mut id: Option<String> = None;
        for tok in rest.split(',') {
            let tok = tok.trim();
            if tok.is_empty() {
                continue;
            }
            if let Some(after) = tok.strip_prefix("after ") {
                if let Some(&(_, end)) = ids.get(after.trim()) {
                    start = Some(end);
                }
                continue;
            }
            if let Some(d) = parse_date(tok) {
                start = Some(d);
                continue;
            }
            if let Some(d) = parse_duration(tok) {
                days = Some(d);
                continue;
            }
            match tok {
                "milestone" => {
                    milestone = true;
                    days = Some(0);
                }
                "done" | "active" | "crit" => {}
                other => {
                    if id.is_none() {
                        id = Some(other.to_string());
                    }
                }
            }
        }

        let start = start.unwrap_or(cursor);
        let days = days.unwrap_or(1).max(if milestone { 0 } else { 1 });
        cursor = start + days;
        if let Some(i) = id {
            ids.insert(i, (start, start + days));
        }
        if g.sections.is_empty() {
            g.sections.push(Section {
                name: String::new(),
                tasks: Vec::new(),
            });
        }
        g.sections.last_mut().unwrap().tasks.push(Task {
            name,
            start,
            days,
            milestone,
        });
    }
    if g.sections.iter().all(|s| s.tasks.is_empty()) {
        return None;
    }
    Some(g)
}

fn parse_date(s: &str) -> Option<i32> {
    let mut it = s.split('-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

fn parse_duration(s: &str) -> Option<i32> {
    let unit = s.chars().last()?.to_ascii_lowercase();
    let n: i32 = s[..s.len() - 1].parse().ok()?;
    (n > 0).then_some(match unit {
        'd' => n,
        'w' => n * 7,
        'm' => n * 30,
        'y' => n * 365,
        'h' => (n / 24).max(1),
        _ => return None,
    })
}

pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    Some(layout_gantt(&parse(src)?, metrics, size))
}

pub fn layout_gantt(g: &Gantt, metrics: &Metrics, size: f32) -> DBox {
    let line_h = size * LINE_RATIO;
    let row_h = size * ROW_RATIO;
    let pad = line_h * 0.6;

    let tasks = || g.sections.iter().flat_map(|s| s.tasks.iter());
    let min = tasks().map(|t| t.start).min().unwrap_or(0);
    let max = tasks()
        .map(|t| t.start + t.days.max(1))
        .max()
        .unwrap_or(min + 1)
        .max(min + 1);
    let span = (max - min) as f32;
    // 每天宽度：整体宽度目标约 28 行高，跨度大就压到 2px（条形仍可见）
    let day_w = (line_h * 28.0 / span).clamp(2.0, line_h * 2.0);
    let name_w = tasks()
        .map(|t| measure(metrics, size, &t.name))
        .fold(0.0f32, f32::max)
        + pad * 2.0;

    let title_h = if g.title.is_empty() {
        0.0
    } else {
        line_h * 1.8
    };
    let head_h = line_h * 1.6;
    let mut h = title_h + head_h + pad;
    for s in &g.sections {
        if !s.name.is_empty() {
            h += row_h * 0.95;
        }
        h += s.tasks.len() as f32 * row_h;
    }
    let chart_w = span * day_w;
    let w = name_w + chart_w + pad;

    let mut out = DBox {
        w,
        h,
        shapes: Vec::new(),
        glyphs: Vec::new(),
    };
    let x0 = name_w;

    if !g.title.is_empty() {
        let tw = measure(metrics, size * 1.1, &g.title);
        out.glyphs.push(DGlyph {
            x: (w - tw) * 0.5,
            y: title_h - line_h * 0.45,
            text: g.title.clone(),
            size: size * 1.1,
            bold: true,
        });
    }

    // 时间轴：一条基线 + 刻度 + 月-日
    let axis_y = title_h + head_h - line_h * 0.5;
    out.shapes.push(DShape {
        pts: vec![(x0, axis_y), (x0 + chart_w, axis_y)],
        closed: false,
        dashed: false,
        thick: false,
        fill: false,
    });
    let step = tick_step(span);
    let mut d = 0i32;
    while d as f32 <= span + 0.001 {
        let x = x0 + d as f32 * day_w;
        out.shapes.push(DShape {
            pts: vec![(x, axis_y), (x, axis_y + 4.0)],
            closed: false,
            dashed: false,
            thick: false,
            fill: false,
        });
        let (_, m, dd) = civil_from_days(min + d);
        let label = format!("{m:02}-{dd:02}");
        let tw = measure(metrics, size * 0.85, &label);
        out.glyphs.push(DGlyph {
            x: x - tw * 0.5,
            y: axis_y - 6.0,
            text: label,
            size: size * 0.85,
            bold: false,
        });
        d += step;
    }

    // 任务行
    let bar_h = row_h * 0.52;
    let mut y = title_h + head_h;
    for s in &g.sections {
        if !s.name.is_empty() {
            out.glyphs.push(DGlyph {
                x: pad * 0.4,
                y: y + row_h * 0.62,
                text: s.name.clone(),
                size: size * 0.95,
                bold: true,
            });
            out.shapes.push(DShape {
                pts: vec![(0.0, y + row_h * 0.82), (w, y + row_h * 0.82)],
                closed: false,
                dashed: false,
                thick: false,
                fill: false,
            });
            y += row_h * 0.95;
        }
        for t in &s.tasks {
            out.glyphs.push(DGlyph {
                x: pad,
                y: y + row_h * 0.5 + line_h * 0.28,
                text: t.name.clone(),
                size,
                bold: false,
            });
            let bx = x0 + (t.start - min) as f32 * day_w;
            let by = y + (row_h - bar_h) * 0.5;
            let pts = if t.milestone {
                let (mx, c) = (bx + day_w * 0.5, by + bar_h * 0.5);
                let r = bar_h * 0.55;
                vec![
                    (mx, by - r * 0.4),
                    (mx + r, c),
                    (mx, by + bar_h + r * 0.4),
                    (mx - r, c),
                ]
            } else {
                let bw = (t.days as f32 * day_w).max(5.0);
                vec![
                    (bx, by),
                    (bx + bw, by),
                    (bx + bw, by + bar_h),
                    (bx, by + bar_h),
                ]
            };
            out.shapes.push(DShape {
                pts,
                closed: true,
                dashed: false,
                thick: false,
                fill: false,
            });
            y += row_h;
        }
    }
    out
}

/// 刻度间隔：让整条轴上不超过 7 个刻度
fn tick_step(span: f32) -> i32 {
    for s in [1, 2, 3, 5, 7, 10, 14, 21, 30, 60, 90, 180, 365] {
        if span / s as f32 <= 7.0 {
            return s;
        }
    }
    365
}

/// 1970-01-01 起的天数（Howard Hinnant 的民用历算法）
fn days_from_civil(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i32 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i32) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Metrics {
        Metrics::default().with_measure(|_| 10.0)
    }

    #[test]
    fn civil_days_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2024 是闰年，2 月 29 存在
        let d = days_from_civil(2024, 2, 29);
        assert_eq!(civil_from_days(d), (2024, 2, 29));
        assert_eq!(days_from_civil(2024, 3, 1) - d, 1);
    }

    #[test]
    fn parses_sections_and_after_references() {
        let g = parse(
            "gantt\n title 计划\n section 设计\n 需求 :a1, 2024-01-01, 10d\n 评审 :a2, after a1, 3d\n section 开发\n 实现 :b1, 2024-01-20, 2w",
        )
        .unwrap();
        assert_eq!(g.title, "计划");
        assert_eq!(g.sections.len(), 2);
        assert_eq!(
            g.sections[0].tasks[1].start,
            g.sections[0].tasks[0].start + 10
        );
        assert_eq!(g.sections[1].tasks[0].days, 14);
    }

    #[test]
    fn bars_start_at_their_own_date() {
        let g = parse("gantt\n 甲 : 2024-01-01, 2d\n 乙 : 2024-01-05, 2d").unwrap();
        let b = layout_gantt(&g, &m(), 16.0);
        let bars: Vec<&DShape> = b.shapes.iter().filter(|s| s.closed).collect();
        assert_eq!(bars.len(), 2);
        // 后一个任务应当更靠右，且不与前一个条重叠
        let x0 = |s: &DShape| s.pts.iter().map(|p| p.0).fold(f32::MAX, f32::min);
        let x1 = |s: &DShape| s.pts.iter().map(|p| p.0).fold(f32::MIN, f32::max);
        assert!(x0(bars[1]) > x1(bars[0]));
    }
}
