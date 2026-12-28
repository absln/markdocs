//! 类图：`class 名字 { 成员 }` + 关系行。
//!
//! 关系按 mermaid 的写法取方向：`A <|-- B` 是 B 继承 A（A 在上），
//! `A *-- B` / `A o-- B` 是整体在左、部分在右，`A --> B` 从左指到右，反向符号对称处理。
//! 布局沿用流程图那套「最长路径分层 + 层内横排居中」。

use crate::layout::Metrics;

use super::{DBox, DGlyph, DShape, measure};

const LINE_RATIO: f32 = 1.45;
const GAP_B: f32 = 34.0;
const GAP_A: f32 = 56.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    pub name: String,
    pub attrs: Vec<String>,
    pub methods: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Inherit,
    Compose,
    Aggregate,
    Assoc,
    Depend,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rel {
    pub from: usize,
    pub to: usize,
    pub label: Option<String>,
    pub kind: Kind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClassDiagram {
    pub classes: Vec<Class>,
    pub rels: Vec<Rel>,
}

pub fn parse(src: &str) -> Option<ClassDiagram> {
    let mut d = ClassDiagram::default();
    let mut open: Option<usize> = None;
    for (k, raw) in src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .enumerate()
    {
        if k == 0 {
            continue;
        }
        if raw == "}" {
            open = None;
            continue;
        }
        if let Some(i) = open {
            let line = raw
                .trim_start_matches(['+', '-', '#', '~'])
                .trim()
                .to_string();
            if line.is_empty() {
                continue;
            }
            if line.contains('(') {
                d.classes[i].methods.push(line);
            } else {
                d.classes[i].attrs.push(line);
            }
            continue;
        }
        if let Some(rest) = raw.strip_prefix("class ") {
            let body = rest.trim();
            let name = body.trim_end_matches('{').trim().to_string();
            let i = ensure(&mut d, &name);
            if body.ends_with('{') || body.contains('{') {
                open = Some(i);
            }
            continue;
        }
        if ["direction", "note", "style", "cssClass", "classDef", "link"]
            .iter()
            .any(|p| raw.starts_with(p))
        {
            continue;
        }
        if let Some(rel) = parse_rel(raw, &mut d) {
            d.rels.push(rel);
        }
    }
    if d.classes.is_empty() {
        return None;
    }
    Some(d)
}

fn ensure(d: &mut ClassDiagram, name: &str) -> usize {
    if let Some(i) = d.classes.iter().position(|c| c.name == name) {
        return i;
    }
    d.classes.push(Class {
        name: name.to_string(),
        attrs: Vec::new(),
        methods: Vec::new(),
    });
    d.classes.len() - 1
}

fn parse_rel(raw: &str, d: &mut ClassDiagram) -> Option<Rel> {
    // 长符号在前：`--` 不能先吃掉 `-->`
    const SYMS: [(&str, Kind, bool); 14] = [
        ("<|--", Kind::Inherit, true),
        ("--|>", Kind::Inherit, false),
        ("<|..", Kind::Inherit, true),
        ("..|>", Kind::Inherit, false),
        ("*--", Kind::Compose, true),
        ("--*", Kind::Compose, false),
        ("o--", Kind::Aggregate, true),
        ("--o", Kind::Aggregate, false),
        ("-->", Kind::Assoc, true),
        ("<--", Kind::Assoc, false),
        ("..>", Kind::Depend, true),
        ("<..", Kind::Depend, false),
        ("--", Kind::Assoc, true),
        ("..", Kind::Depend, true),
    ];
    for (sym, kind, left_first) in SYMS {
        let Some(p) = raw.find(sym) else { continue };
        let left = raw[..p].trim();
        let right = raw[p + sym.len()..].trim();
        if left.is_empty() || right.is_empty() {
            return None;
        }
        let (raw_right, label) = match right.split_once(':') {
            Some((n, l)) => (n.trim(), Some(l.trim().to_string())),
            None => (right, None),
        };
        let (a, b) = if left_first {
            (ensure(d, left), ensure(d, raw_right))
        } else {
            (ensure(d, raw_right), ensure(d, left))
        };
        return Some(Rel {
            from: a,
            to: b,
            label: label.filter(|l| !l.is_empty()),
            kind,
        });
    }
    None
}

pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    Some(layout_class(&parse(src)?, metrics, size))
}

pub fn layout_class(d: &ClassDiagram, metrics: &Metrics, size: f32) -> DBox {
    let line_h = size * LINE_RATIO;
    let pad = line_h * 0.6;
    let n = d.classes.len();

    let dims: Vec<(f32, f32)> = d
        .classes
        .iter()
        .map(|c| {
            let tw = std::iter::once(&c.name)
                .chain(&c.attrs)
                .chain(&c.methods)
                .map(|s| measure(metrics, size, s))
                .fold(0.0f32, f32::max);
            let rows = c.attrs.len() + c.methods.len();
            let mut h = line_h * (1.0 + rows as f32) + pad * 1.2;
            if !c.attrs.is_empty() {
                h += line_h * 0.25;
            }
            if !c.methods.is_empty() && !c.attrs.is_empty() {
                h += line_h * 0.25;
            }
            ((tw + pad * 2.0).max(size * 5.5), h)
        })
        .collect();

    // 分层：最长路径，环靠迭代上限收敛
    let mut layer = vec![0usize; n];
    for _ in 0..n {
        let mut moved = false;
        for r in &d.rels {
            if layer[r.to] < layer[r.from] + 1 {
                layer[r.to] = layer[r.from] + 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let depth = layer.iter().copied().max().unwrap_or(0) + 1;
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); depth];
    for (i, &l) in layer.iter().enumerate() {
        rows[l].push(i);
    }

    let row_w: Vec<f32> = rows
        .iter()
        .map(|r| {
            r.iter()
                .enumerate()
                .map(|(k, &i)| dims[i].0 + if k > 0 { GAP_B } else { 0.0 })
                .sum()
        })
        .collect();
    let total_w = row_w.iter().copied().fold(0.0f32, f32::max);

    let mut pos = vec![(0.0f32, 0.0f32); n];
    let mut y = 0.0f32;
    for (ri, row) in rows.iter().enumerate() {
        let thick = row.iter().map(|&i| dims[i].1).fold(0.0f32, f32::max);
        let mut x = (total_w - row_w[ri]) * 0.5;
        for &i in row {
            pos[i] = (x, y + (thick - dims[i].1) * 0.5);
            x += dims[i].0 + GAP_B;
        }
        y += thick + GAP_A;
    }
    let (w, h) = (total_w, (y - GAP_A).max(0.0));

    let mut out = DBox {
        w: w + 1.0,
        h: h + 1.0,
        shapes: Vec::new(),
        glyphs: Vec::new(),
    };

    for (i, c) in d.classes.iter().enumerate() {
        let (x, cy) = pos[i];
        let (cw, ch) = dims[i];
        out.shapes.push(DShape {
            pts: vec![(x, cy), (x + cw, cy), (x + cw, cy + ch), (x, cy + ch)],
            closed: true,
            dashed: false,
            thick: false,
            fill: false,
        });
        // 标题
        let tw = measure(metrics, size, &c.name);
        out.glyphs.push(DGlyph {
            x: x + (cw - tw) * 0.5,
            y: cy + pad * 0.6 + size * 0.5,
            text: c.name.clone(),
            size,
            bold: true,
        });
        let mut ly = cy + pad * 0.6 + line_h;
        if !c.attrs.is_empty() {
            out.shapes.push(DShape {
                pts: vec![(x, ly + line_h * 0.12), (x + cw, ly + line_h * 0.12)],
                closed: false,
                dashed: false,
                thick: false,
                fill: false,
            });
            ly += line_h * 0.25;
            for a in &c.attrs {
                out.glyphs.push(DGlyph {
                    x: x + pad * 0.7,
                    y: ly + size * 0.55,
                    text: a.clone(),
                    size: size * 0.92,
                    bold: false,
                });
                ly += line_h;
            }
        }
        if !c.methods.is_empty() {
            if !c.attrs.is_empty() {
                out.shapes.push(DShape {
                    pts: vec![(x, ly + line_h * 0.12), (x + cw, ly + line_h * 0.12)],
                    closed: false,
                    dashed: false,
                    thick: false,
                    fill: false,
                });
                ly += line_h * 0.25;
            }
            for m in &c.methods {
                out.glyphs.push(DGlyph {
                    x: x + pad * 0.7,
                    y: ly + size * 0.55,
                    text: m.clone(),
                    size: size * 0.92,
                    bold: false,
                });
                ly += line_h;
            }
        }
    }

    for r in &d.rels {
        let (fx, fy) = pos[r.from];
        let (fw, fh) = dims[r.from];
        let (tx, ty) = pos[r.to];
        let (tw2, th) = dims[r.to];
        // 父/整体在下、子/部分在上时，线要反过来接：起点取节点相对的一边
        let down = ty + th * 0.5 >= fy + fh * 0.5;
        let a = (fx + fw * 0.5, if down { fy + fh } else { fy });
        let b = (tx + tw2 * 0.5, if down { ty } else { ty + th });
        let dashed = matches!(r.kind, Kind::Depend);
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2))
            .sqrt()
            .max(0.001);
        let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
        let back = marker_len(r.kind, size);
        out.shapes.push(DShape {
            pts: vec![a, (b.0 - ux * back, b.1 - uy * back)],
            closed: false,
            dashed,
            thick: false,
            fill: false,
        });
        out.shapes.push(marker(r.kind, b, (ux, uy), size));
        if let Some(lab) = &r.label {
            let lw = measure(metrics, size * 0.85, lab);
            out.glyphs.push(DGlyph {
                x: (a.0 + b.0) * 0.5 + uy.abs() * lw * 0.5 + 2.0,
                y: (a.1 + b.1) * 0.5 - 3.0,
                text: lab.clone(),
                size: size * 0.85,
                bold: false,
            });
        }
    }
    out
}

/// 端点标记占掉线头多少长度，线要提前停
fn marker_len(kind: Kind, size: f32) -> f32 {
    match kind {
        Kind::Inherit => size * 0.95,
        Kind::Compose | Kind::Aggregate => size * 1.1,
        Kind::Assoc | Kind::Depend => size * 0.75,
    }
}

fn marker(kind: Kind, tip: (f32, f32), dir: (f32, f32), size: f32) -> DShape {
    let (ux, uy) = dir;
    let (px, py) = (-uy, ux);
    let l = marker_len(kind, size);
    let half = match kind {
        Kind::Inherit => l * 0.55,
        Kind::Compose | Kind::Aggregate => l * 0.38,
        _ => l * 0.42,
    };
    // 三角/菱形都从「尖端」往反方向铺
    let _ = (px, py);
    let back = (tip.0 - ux * l, tip.1 - uy * l);
    let mid = (tip.0 - ux * l * 0.5, tip.1 - uy * l * 0.5);
    let pts = match kind {
        Kind::Inherit | Kind::Assoc | Kind::Depend => vec![
            tip,
            (back.0 + px * half, back.1 + py * half),
            (back.0 - px * half, back.1 - py * half),
        ],
        Kind::Compose | Kind::Aggregate => vec![
            tip,
            (mid.0 + px * half, mid.1 + py * half),
            back,
            (mid.0 - px * half, mid.1 - py * half),
        ],
    };
    DShape {
        pts,
        closed: true,
        dashed: false,
        thick: false,
        fill: matches!(kind, Kind::Compose | Kind::Assoc | Kind::Depend),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Metrics {
        Metrics::default().with_measure(|_| 10.0)
    }

    #[test]
    fn parses_members_and_relations() {
        let d = parse(
            "classDiagram\n class Animal {\n  +String name\n  +eat()\n }\n Animal <|-- Dog : 继承\n Dog *-- Leg",
        )
        .unwrap();
        assert_eq!(d.classes.len(), 3);
        assert_eq!(d.classes[0].name, "Animal");
        assert_eq!(d.classes[0].attrs, vec!["String name".to_string()]);
        assert_eq!(d.classes[0].methods, vec!["eat()".to_string()]);
        assert_eq!(d.rels.len(), 2);
        // `Animal <|-- Dog`：父在左、子在右
        assert_eq!(d.rels[0].from, 0);
        assert_eq!(d.rels[0].to, 1);
        assert_eq!(d.rels[0].label.as_deref(), Some("继承"));
        assert_eq!(d.rels[1].kind, Kind::Compose);
    }

    #[test]
    fn parent_sits_above_child() {
        let d = parse("classDiagram\n Animal <|-- Dog").unwrap();
        let b = layout_class(&d, &m(), 16.0);
        let y_of = |t: &str| b.glyphs.iter().find(|g| g.text == t).map(|g| g.y).unwrap();
        assert!(y_of("Animal") < y_of("Dog"));
    }

    #[test]
    fn always_draws_a_marker_at_the_target() {
        let d = parse("classDiagram\n A <|-- B\n B *-- C\n C --> D").unwrap();
        let b = layout_class(&d, &m(), 16.0);
        // 每个类一个框 + 每条边一个标记
        let closed = b.shapes.iter().filter(|s| s.closed).count();
        assert_eq!(closed, 4 + 3);
    }
}
