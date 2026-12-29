//! ER 图：`ENTITY { 属性 }` 与 `A ||--o{ B : 关系`。
//!
//! 实体按网格摆（列数取平方根），关系画成框心到框心的直线，两端标基数
//! （`||` = 1、`o|` = 0..1、`}|` = N、`o{` = 0..N），关系名压在线的中点。

use crate::layout::Metrics;
use crate::model::Style;

use super::{DBox, DGlyph, DShape, measure};

#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub name: String,
    pub attrs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rel {
    pub from: usize,
    pub to: usize,
    pub label: String,
    pub left: String,
    pub right: String,
}

pub fn parse(src: &str) -> Option<(Vec<Entity>, Vec<Rel>)> {
    let mut ents: Vec<Entity> = Vec::new();
    let mut rels: Vec<Rel> = Vec::new();
    let mut open: Option<usize> = None;
    let mut order: Vec<String> = Vec::new();

    for (k, line) in src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .enumerate()
    {
        if k == 0 {
            continue; // erDiagram
        }
        // 属性块内部
        if let Some(idx) = open {
            if line == "}" {
                open = None;
                continue;
            }
            // `string name PK "注释"` → 只留「类型 名字」
            let mut words: Vec<&str> = line.split_whitespace().collect();
            while matches!(words.last(), Some(&"PK") | Some(&"FK") | Some(&"UK")) {
                words.pop();
            }
            let attr: Vec<&str> = words.into_iter().take(2).collect();
            if !attr.is_empty() {
                ents[idx].attrs.push(attr.join(" "));
            }
            continue;
        }
        if let Some(rest) = line.strip_suffix('{') {
            let name = rest.trim().to_string();
            let idx = entity(&mut ents, &mut order, &name);
            open = Some(idx);
            continue;
        }
        // 关系：`A ||--o{ B : 名字`
        let split = line.split_once("--").or_else(|| line.split_once(".."));
        let Some((lhs, rhs)) = split else {
            // 单行实体声明 `ENTITY` 也认
            entity(&mut ents, &mut order, line);
            continue;
        };
        let (lname, lcard) = card_at_end(lhs);
        let (rcard, rname, label) = {
            let (rbody, label) = match rhs.split_once(':') {
                Some((b, l)) => (b, l.trim().to_string()),
                None => (rhs, String::new()),
            };
            let (card, name) = card_at_start(rbody);
            (card, name, label)
        };
        if lname.is_empty() || rname.is_empty() {
            continue;
        }
        let from = entity(&mut ents, &mut order, &lname);
        let to = entity(&mut ents, &mut order, &rname);
        rels.push(Rel {
            from,
            to,
            label,
            left: card_text(&lcard).to_string(),
            right: card_text(&rcard).to_string(),
        });
    }
    if ents.is_empty() {
        return None;
    }
    Some((ents, rels))
}

fn entity(ents: &mut Vec<Entity>, order: &mut Vec<String>, name: &str) -> usize {
    if let Some(i) = order.iter().position(|n| n == name) {
        return i;
    }
    order.push(name.to_string());
    ents.push(Entity {
        name: name.to_string(),
        attrs: Vec::new(),
    });
    ents.len() - 1
}

fn is_card(c: char) -> bool {
    "|o{}".contains(c)
}

/// 从尾部剥掉两字符的基数记号（`CUSTOMER ||` → `CUSTOMER`）
fn card_at_end(s: &str) -> (String, String) {
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    if n >= 2 && is_card(chars[n - 2]) && is_card(chars[n - 1]) {
        let name: String = chars[..n - 2].iter().collect();
        (
            name.trim().to_string(),
            format!("{}{}", chars[n - 2], chars[n - 1]),
        )
    } else {
        (s.trim().to_string(), String::new())
    }
}

/// 从头部剥掉两字符的基数记号（`o{ ORDER` → `ORDER`）
fn card_at_start(s: &str) -> (String, String) {
    let s = s.trim_start();
    let chars: Vec<char> = s.chars().collect();
    if chars.len() >= 3 && is_card(chars[0]) && is_card(chars[1]) {
        let name: String = chars[2..].iter().collect();
        (format!("{}{}", chars[0], chars[1]), name.trim().to_string())
    } else {
        (String::new(), s.to_string())
    }
}

fn card_text(c: &str) -> &'static str {
    match c {
        "||" => "1",
        "|o" | "o|" => "0..1",
        "}|" | "|{" => "N",
        "o{" | "{o" | "}o" | "o}" => "0..N",
        _ => "",
    }
}

pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    let (ents, rels) = parse(src)?;
    let line_h = size * 1.5;
    let pad = size * 0.9;
    // 两框之间要留得下关系名，否则标签只能压在框上
    let gap = size * 5.0;

    // 每个框的尺寸：标题一行 + 每属性一行
    let dims: Vec<(f32, f32)> = ents
        .iter()
        .map(|e| {
            let tw = e
                .attrs
                .iter()
                .map(|a| measure(metrics, size * 0.86, a))
                .fold(measure(metrics, size, &e.name), f32::max);
            (tw + pad * 2.0, (e.attrs.len() + 1) as f32 * line_h + pad)
        })
        .collect();

    let n = ents.len();
    let cols = (n as f32).sqrt().ceil().max(1.0) as usize;
    let rows = n.div_ceil(cols);
    let mut col_w = vec![0.0f32; cols];
    for (i, d) in dims.iter().enumerate() {
        let c = i % cols;
        col_w[c] = col_w[c].max(d.0);
    }
    let mut row_h = vec![0.0f32; rows.max(1)];
    for (i, d) in dims.iter().enumerate() {
        let r = i / cols;
        row_h[r] = row_h[r].max(d.1);
    }
    let mut xs = Vec::with_capacity(cols);
    let mut x = 0.0f32;
    for w in &col_w {
        xs.push(x);
        x += w + gap;
    }
    let w = (x - gap).max(1.0);
    let mut ys = Vec::with_capacity(rows);
    let mut y = 0.0f32;
    for h in &row_h {
        ys.push(y);
        y += h + gap * 0.7;
    }
    let h = (y - gap * 0.7).max(1.0);

    let mut out = DBox {
        w,
        h,
        shapes: Vec::new(),
        glyphs: Vec::new(),
    };

    // 框：左上角在 (xs[col] + 居中偏移, ys[row])
    let mut origin: Vec<(f32, f32)> = Vec::with_capacity(n);
    for (i, d) in dims.iter().enumerate() {
        let c = i % cols;
        let r = i / cols;
        let ox = xs[c] + (col_w[c] - d.0) * 0.5;
        let oy = ys[r] + (row_h[r] - d.1) * 0.5;
        origin.push((ox, oy));
        out.shapes.push(DShape {
            pts: vec![
                (ox, oy),
                (ox + d.0, oy),
                (ox + d.0, oy + d.1),
                (ox, oy + d.1),
            ],
            closed: true,
            dashed: false,
            thick: false,
            fill: false,
        });
        // 标题栏分隔线
        out.shapes.push(DShape {
            pts: vec![(ox, oy + line_h), (ox + d.0, oy + line_h)],
            closed: false,
            dashed: false,
            thick: false,
            fill: false,
        });
        out.glyphs.push(DGlyph {
            x: ox + pad,
            y: oy + line_h * 0.5 + size * 0.34,
            text: ents[i].name.clone(),
            size,
            bold: true,
        });
        for (k, a) in ents[i].attrs.iter().enumerate() {
            out.glyphs.push(DGlyph {
                x: ox + pad,
                y: oy + line_h * (k as f32 + 1.0) + line_h * 0.5 + size * 0.3,
                text: a.clone(),
                size: size * 0.9,
                bold: false,
            });
        }
    }

    // 关系：框心到框心，线在框边收住
    for r in &rels {
        let (fx, fy) = origin[r.from];
        let (fw, fh) = dims[r.from];
        let (tx, ty) = origin[r.to];
        let (tw, th) = dims[r.to];
        let a = (fx + fw * 0.5, fy + fh * 0.5);
        let b = (tx + tw * 0.5, ty + th * 0.5);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (ux, uy) = (dx / len, dy / len);
        // 沿着连线从框心推到框边界外一点：按矩形边界取两轴缩放里较小的那个
        let push = |cx: f32, cy: f32, hw: f32, hh: f32, sgn: f32| -> (f32, f32) {
            let kx = if ux.abs() < 1e-4 {
                f32::MAX
            } else {
                hw / ux.abs()
            };
            let ky = if uy.abs() < 1e-4 {
                f32::MAX
            } else {
                hh / uy.abs()
            };
            let k = kx.min(ky) + size * 0.5;
            (cx + ux * k * sgn, cy + uy * k * sgn)
        };
        let p1 = push(a.0, a.1, fw * 0.5, fh * 0.5, 1.0);
        let p2 = push(b.0, b.1, tw * 0.5, th * 0.5, -1.0);
        out.shapes.push(DShape {
            pts: vec![p1, p2],
            closed: false,
            dashed: false,
            thick: false,
            fill: false,
        });
        let mx = (p1.0 + p2.0) * 0.5;
        let my = (p1.1 + p2.1) * 0.5;
        if !r.label.is_empty() {
            let lw = measure(metrics, size * 0.88, &r.label);
            out.glyphs.push(DGlyph {
                x: mx - lw * 0.5,
                y: my - size * 0.42,
                text: r.label.clone(),
                size: size * 0.88,
                bold: false,
            });
        }
        for (p, dir, card) in [(p1, 1.0f32, &r.left), (p2, -1.0, &r.right)] {
            if card.is_empty() {
                continue;
            }
            let cw = measure(metrics, size * 0.82, card);
            out.glyphs.push(DGlyph {
                x: p.0 + dir * size * 0.5 - cw * 0.5,
                y: p.1 - size * 0.3,
                text: card.to_string(),
                size: size * 0.82,
                bold: false,
            });
        }
        let _ = Style::PLAIN;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Metrics {
        Metrics::default().with_measure(|_| 10.0)
    }

    #[test]
    fn parses_entities_attrs_and_cards() {
        let (ents, rels) = parse(
            "erDiagram\n CUSTOMER ||--o{ ORDER : places\n ORDER {\n string id PK\n string 备注\n }",
        )
        .unwrap();
        assert_eq!(ents.len(), 2);
        assert_eq!(ents[1].attrs, vec!["string id", "string 备注"]);
        assert_eq!(rels[0].left, "1");
        assert_eq!(rels[0].right, "0..N");
        assert_eq!(rels[0].label, "places");
    }

    #[test]
    fn boxes_stack_and_relations_draw_one_line() {
        let b = layout(
            "erDiagram\n CUSTOMER ||--o{ ORDER : places\n ORDER {\n string id PK\n }",
            &m(),
            16.0,
        )
        .unwrap();
        assert!(b.shapes.len() >= 3);
        assert!(b.glyphs.iter().any(|g| g.text == "places"));
        assert!(b.glyphs.iter().any(|g| g.text == "1"));
    }
}
