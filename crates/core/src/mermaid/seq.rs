//! 时序图：`participant` / `actor` 声明，`A->>B: 文本` 消息，`Note right of A: 文本` 备注，
//! `loop` / `alt` / `opt` / `par` / `critical` / `break` 块画成带标签的分区框
//! （`else` 分支用虚线隔开）。`activate` / `deactivate` / `autonumber` 仍只跳过不建模。

use crate::layout::Metrics;

use super::{DBox, DGlyph, DShape, measure};

const LINE_RATIO: f32 = 1.45;

#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    pub id: String,
    pub name: String,
    pub is_actor: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Message {
        from: usize,
        to: usize,
        text: String,
        dashed: bool,
        arrow: bool,
    },
    Note {
        at: usize,
        text: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seq {
    pub actors: Vec<Actor>,
    pub items: Vec<Item>,
    /// `loop` / `alt` 这类块：`start`/`end` 是 `items` 的行号区间
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub start: usize,
    pub end: usize,
    /// 原样的块头（`loop 每天`），画在分区标签页里
    pub label: String,
    /// `alt` 的分支分界：行号 + `else 条件`
    pub else_marks: Vec<(usize, String)>,
}

const ARROWS: [&str; 6] = ["-->>", "->>", "--x", "-->", "-x", "->"];

pub fn parse(src: &str) -> Option<Seq> {
    let mut s = Seq::default();
    let mut open: Vec<Block> = Vec::new();
    for (k, line) in src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .enumerate()
    {
        if k == 0 {
            continue;
        }
        let low = line.to_ascii_lowercase();
        let head = low.split_whitespace().next().unwrap_or("");
        if matches!(head, "loop" | "alt" | "opt" | "par" | "critical" | "break") {
            open.push(Block {
                start: s.items.len(),
                end: 0,
                label: line.to_string(),
                else_marks: Vec::new(),
            });
            continue;
        }
        if head == "else" {
            if let Some(top) = open.last_mut() {
                top.else_marks.push((s.items.len(), line.to_string()));
            }
            continue;
        }
        if head == "end" {
            if let Some(mut b) = open.pop() {
                b.end = s.items.len();
                s.blocks.push(b);
            }
            continue;
        }
        if ["activate ", "deactivate ", "autonumber", "title ", "rect "]
            .iter()
            .any(|p| low.starts_with(p))
        {
            continue;
        }
        if let Some(rest) = line.strip_prefix("participant ") {
            let (id, name) = split_alias(rest);
            push_actor(&mut s, &id, &name, false);
            continue;
        }
        if let Some(rest) = line.strip_prefix("actor ") {
            let (id, name) = split_alias(rest);
            push_actor(&mut s, &id, &name, true);
            continue;
        }
        let note = line
            .strip_prefix("Note ")
            .or_else(|| line.strip_prefix("note "));
        if let Some(rest) = note {
            let (who, text) = rest.split_once(':').unwrap_or((rest, ""));
            let who = who
                .replace("right of ", "")
                .replace("left of ", "")
                .replace("over ", "");
            let id = who.split(',').next().unwrap_or("").trim().to_string();
            let at = push_actor(&mut s, &id, &id, false);
            s.items.push(Item::Note {
                at,
                text: text.trim().to_string(),
            });
            continue;
        }
        let mut hit = false;
        for a in ARROWS {
            let Some(p) = line.find(a) else { continue };
            let left = line[..p].trim();
            let right = &line[p + a.len()..];
            let (to, text) = right.split_once(':').unwrap_or((right, ""));
            let from = push_actor(&mut s, left, left, false);
            let to = push_actor(&mut s, to.trim(), to.trim(), false);
            s.items.push(Item::Message {
                from,
                to,
                text: text.trim().to_string(),
                dashed: a.starts_with("--"),
                arrow: !a.ends_with('x'),
            });
            hit = true;
            break;
        }
        let _ = hit;
    }
    if s.actors.is_empty() {
        return None;
    }
    Some(s)
}

fn split_alias(rest: &str) -> (String, String) {
    match rest.split_once(" as ") {
        Some((id, name)) => (id.trim().to_string(), name.trim().to_string()),
        None => (rest.trim().to_string(), rest.trim().to_string()),
    }
}

fn push_actor(s: &mut Seq, id: &str, name: &str, is_actor: bool) -> usize {
    let id = id.trim();
    if let Some(i) = s.actors.iter().position(|a| a.id == id) {
        return i;
    }
    s.actors.push(Actor {
        id: id.to_string(),
        name: name.trim().to_string(),
        is_actor,
    });
    s.actors.len() - 1
}

pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    Some(layout_seq(&parse(src)?, metrics, size))
}

pub fn layout_seq(s: &Seq, metrics: &Metrics, size: f32) -> DBox {
    let line_h = size * LINE_RATIO;
    let pad = line_h * 0.6;
    let head_h = line_h * 2.0;
    let row_h = line_h * 2.2;
    let gap = size * 1.2;

    let col_w: Vec<f32> = s
        .actors
        .iter()
        .map(|a| measure(metrics, size, &a.name).max(size * 4.0) + pad * 2.0)
        .collect();
    let mut cx: Vec<f32> = Vec::new();
    let mut x = pad;
    for w in &col_w {
        cx.push(x + w * 0.5);
        x += w + gap;
    }
    let w = (x - gap + pad).max(1.0);
    let h = head_h + s.items.len() as f32 * row_h + line_h * 0.6;

    let mut out = DBox {
        w,
        h,
        shapes: Vec::new(),
        glyphs: Vec::new(),
    };

    for (i, a) in s.actors.iter().enumerate() {
        let bw = col_w[i];
        let bx = cx[i] - bw * 0.5;
        out.shapes
            .push(box_shape(bx, pad * 0.4, bw, head_h - pad * 0.8));
        let tw = measure(metrics, size, &a.name);
        out.glyphs.push(DGlyph {
            x: cx[i] - tw * 0.5,
            y: pad * 0.4 + (head_h - pad * 0.8) * 0.5 + size * 0.34,
            text: a.name.clone(),
            size,
            bold: true,
        });
        out.shapes.push(DShape {
            pts: vec![(cx[i], head_h), (cx[i], h - pad * 0.4)],
            closed: false,
            dashed: true,
            thick: false,
            fill: false,
        });
    }

    // 块分区：从块首行上沿包到块尾行下沿，左上角一个标签页；`else` 用虚线隔开
    let tab_h = line_h * 0.85;
    let bx0 = (cx
        .iter()
        .enumerate()
        .map(|(i, x)| x - col_w[i] * 0.5)
        .fold(f32::MAX, f32::min)
        - size * 0.2)
        .max(pad * 0.1);
    let bx1 = (cx
        .iter()
        .enumerate()
        .map(|(i, x)| x + col_w[i] * 0.5)
        .fold(f32::MIN, f32::max)
        + size * 0.2)
        .min(w - pad * 0.1);
    for blk in &s.blocks {
        let top = head_h + blk.start as f32 * row_h - tab_h * 0.5;
        let bot = head_h + blk.end as f32 * row_h + size * 0.15;
        out.shapes.push(box_shape(bx0, top, bx1 - bx0, bot - top));
        let lw = (measure(metrics, size * 0.86, &blk.label) + pad * 1.2).min(bx1 - bx0);
        out.shapes.push(box_shape(bx0, top, lw, tab_h));
        out.glyphs.push(DGlyph {
            x: bx0 + pad * 0.5,
            y: top + tab_h * 0.5 + size * 0.3,
            text: blk.label.clone(),
            size: size * 0.86,
            bold: false,
        });
        for (row, label) in &blk.else_marks {
            let y = head_h + *row as f32 * row_h;
            out.shapes.push(DShape {
                pts: vec![(bx0, y), (bx1, y)],
                closed: false,
                dashed: true,
                thick: false,
                fill: false,
            });
            out.glyphs.push(DGlyph {
                x: bx0 + pad * 0.5,
                y: y - size * 0.2,
                text: label.clone(),
                size: size * 0.82,
                bold: false,
            });
        }
    }

    let mut y = head_h;
    for it in &s.items {
        match it {
            Item::Message {
                from,
                to,
                text,
                dashed,
                arrow,
            } => {
                let ly = y + row_h * 0.62;
                if from == to {
                    let d = size * 1.1;
                    out.shapes.push(DShape {
                        pts: vec![
                            (cx[*from], ly - size * 0.28),
                            (cx[*from] + d, ly - size * 0.28),
                            (cx[*from] + d, ly + size * 0.28),
                            (cx[*from], ly + size * 0.28),
                        ],
                        closed: false,
                        dashed: *dashed,
                        thick: false,
                        fill: false,
                    });
                    if *arrow {
                        out.shapes.push(head(
                            (cx[*from] + d, ly + size * 0.28),
                            (cx[*from], ly + size * 0.28),
                            size,
                            true,
                        ));
                    }
                    if !text.is_empty() {
                        out.glyphs.push(DGlyph {
                            x: cx[*from] + d + size * 0.3,
                            y: ly + size * 0.1,
                            text: text.clone(),
                            size: size * 0.92,
                            bold: false,
                        });
                    }
                } else {
                    let (fx, tx) = (cx[*from], cx[*to]);
                    let tip = if tx > fx {
                        tx - size * 0.3
                    } else {
                        tx + size * 0.3
                    };
                    out.shapes.push(DShape {
                        pts: vec![(fx, ly), (tip, ly)],
                        closed: false,
                        dashed: *dashed,
                        thick: false,
                        fill: false,
                    });
                    if *arrow {
                        out.shapes.push(head((fx, ly), (tx, ly), size, true));
                    }
                    if !text.is_empty() {
                        let tw = measure(metrics, size * 0.92, text);
                        out.glyphs.push(DGlyph {
                            x: (fx + tx) * 0.5 - tw * 0.5,
                            y: ly - size * 0.4,
                            text: text.clone(),
                            size: size * 0.92,
                            bold: false,
                        });
                    }
                }
            }
            Item::Note { at, text } => {
                let tw = measure(metrics, size * 0.92, text);
                let nw = tw + pad * 2.0;
                let nh = line_h * 1.2;
                let nx = (cx[*at] - nw * 0.5).max(pad * 0.5);
                let ny = y + row_h * 0.18;
                out.shapes.push(box_shape(nx, ny, nw, nh));
                out.glyphs.push(DGlyph {
                    x: nx + pad,
                    y: ny + nh * 0.5 + size * 0.32,
                    text: text.clone(),
                    size: size * 0.92,
                    bold: false,
                });
            }
        }
        y += row_h;
    }
    out
}

fn box_shape(x: f32, y: f32, w: f32, h: f32) -> DShape {
    DShape {
        pts: vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
        closed: true,
        dashed: false,
        thick: false,
        fill: false,
    }
}

/// 从 `from` 指向 `to` 的箭头三角
fn head(from: (f32, f32), to: (f32, f32), size: f32, fill: bool) -> DShape {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let (ux, uy) = (dx / len, dy / len);
    let l = size * 0.62;
    let base = (to.0 - ux * l, to.1 - uy * l);
    let (px, py) = (-uy, ux);
    let half = l * 0.42;
    DShape {
        pts: vec![
            to,
            (base.0 + px * half, base.1 + py * half),
            (base.0 - px * half, base.1 - py * half),
        ],
        closed: true,
        dashed: false,
        thick: false,
        fill,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Metrics {
        Metrics::default().with_measure(|_| 10.0)
    }

    #[test]
    fn parses_participants_aliases_and_messages() {
        let s = parse(
            "sequenceDiagram\n participant A as 客户端\n participant B\n A->>B: 请求\n B-->>A: 200\n A->>A: 自检",
        )
        .unwrap();
        assert_eq!(s.actors.len(), 2);
        assert_eq!(s.actors[0].name, "客户端");
        assert_eq!(s.items.len(), 3);
        match &s.items[1] {
            Item::Message { text, dashed, .. } => {
                assert_eq!(text, "200");
                assert!(*dashed);
            }
            _ => panic!("第二条不是消息"),
        }
    }

    #[test]
    fn blocks_become_partitions_over_the_message_range() {
        let s =
            parse("sequenceDiagram\n loop 每天\n A->>B: 心跳\n end\n Note right of A: 重试三次")
                .unwrap();
        assert_eq!(s.items.len(), 2);
        assert_eq!(s.blocks.len(), 1);
        assert_eq!(s.blocks[0].label, "loop 每天");
        assert_eq!((s.blocks[0].start, s.blocks[0].end), (0, 1));
        assert!(matches!(s.items[1], Item::Note { .. }));
    }

    #[test]
    fn alt_records_else_marks() {
        let s = parse(
            "sequenceDiagram\n alt 成功\n A->>B: 200\n else 失败\n A->>B: 500\n end",
        )
        .unwrap();
        assert_eq!(s.blocks.len(), 1);
        assert_eq!(s.blocks[0].else_marks.len(), 1);
        assert_eq!(s.blocks[0].else_marks[0].0, 1);
        let b = layout_seq(&s, &m(), 16.0);
        assert!(b.glyphs.iter().any(|g| g.text == "alt 成功"));
        assert!(b.glyphs.iter().any(|g| g.text == "else 失败"));
    }

    #[test]
    fn messages_stack_down_the_canvas() {
        let s = parse("sequenceDiagram\n A->>B: 一\n A->>B: 二").unwrap();
        let b = layout_seq(&s, &m(), 16.0);
        let y_of = |t: &str| b.glyphs.iter().find(|g| g.text == t).map(|g| g.y).unwrap();
        assert!(y_of("一") < y_of("二"));
        assert!(b.h > b.w * 0.3);
    }
}
