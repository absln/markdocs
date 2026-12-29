//! 思维导图：缩进成树，根在中列，一层平分左右，更深的层级各朝外单侧展开。

use super::flow::{self, Shape};
use super::{DBox, DGlyph, DShape, Metrics, measure};

const GAP_X: f32 = 44.0;
const GAP_Y: f32 = 10.0;
const PAD_X: f32 = 12.0;

struct N {
    text: String,
    shape: Shape,
    children: Vec<usize>,
    w: f32,
    h: f32,
}

pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    let mut arena: Vec<N> = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut root: Option<usize> = None;

    for raw in src.lines() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        let indent: usize = line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum();
        if root.is_none() && indent == 0 && t.eq_ignore_ascii_case("mindmap") {
            continue;
        }
        let (text, shape) = parse_node(t);
        if text.is_empty() {
            continue;
        }
        arena.push(N {
            text,
            shape,
            children: Vec::new(),
            w: 0.0,
            h: 0.0,
        });
        let idx = arena.len() - 1;
        if root.is_none() {
            root = Some(idx);
            stack.push((indent, idx));
            continue;
        }
        while stack.last().is_some_and(|&(ind, _)| ind >= indent) {
            stack.pop();
        }
        let parent = stack.last().map(|x| x.1).unwrap_or(0);
        arena[parent].children.push(idx);
        stack.push((indent, idx));
    }

    let root = root?;
    let node_h = (size * 1.7).max(22.0);
    for n in &mut arena {
        n.w = measure(metrics, size, &n.text) + PAD_X * 2.0;
        n.h = node_h;
    }

    let mut box_ = DBox::default();
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;

    // 根居中放在原点
    place_stats(
        &arena, root, 0.0, 0.0, 0.0, &mut box_, &mut min_x, &mut min_y, &mut max_x, &mut max_y,
    );

    // 一轮 place 会把根放在 (0,0)；整图平移回左上角原点
    let off_x = -min_x;
    let off_y = -min_y;
    for g in &mut box_.glyphs {
        g.x += off_x;
        g.y += off_y;
    }
    for s in &mut box_.shapes {
        for p in &mut s.pts {
            p.0 += off_x;
            p.1 += off_y;
        }
    }
    box_.w = max_x - min_x;
    box_.h = max_y - min_y;
    Some(box_)
}

/// 子树纵向总高
fn extent(arena: &[N], idx: usize) -> f32 {
    let n = &arena[idx];
    if n.children.is_empty() {
        return n.h;
    }
    let inner: f32 = n.children.iter().map(|&c| extent(arena, c)).sum::<f32>()
        + GAP_Y * (n.children.len() as f32 - 1.0);
    inner.max(n.h)
}

#[allow(clippy::too_many_arguments)]
fn place_stats(
    arena: &[N],
    idx: usize,
    cx: f32,
    cy: f32,
    // 0 表示根（一层分左右），其余沿用父的方向
    dir: f32,
    out: &mut DBox,
    min_x: &mut f32,
    min_y: &mut f32,
    max_x: &mut f32,
    max_y: &mut f32,
) {
    let n = &arena[idx];
    let (x, y, w, h) = (cx - n.w / 2.0, cy - n.h / 2.0, n.w, n.h);
    *min_x = min_x.min(x);
    *min_y = min_y.min(y);
    *max_x = max_x.max(x + w);
    *max_y = max_y.max(y + h);

    out.shapes.push(DShape {
        pts: flow::outline(n.shape, x, y, w, h),
        closed: true,
        dashed: false,
        thick: false,
        fill: false,
    });
    let fs = if idx == 0 { 1.0 } else { 0.92 };
    out.glyphs.push(DGlyph {
        x: cx - measure_glyph_width(arena, idx) / 2.0,
        y: cy + n.h * 0.22,
        text: n.text.clone(),
        size: n.h / 1.7 * fs,
        bold: idx == 0,
    });

    if n.children.is_empty() {
        return;
    }
    // 只有根一层分左右（前一半向右、后一半向左），更深处一律朝外单侧展开
    if dir == 0.0 {
        let half = n.children.len().div_ceil(2);
        let right_ids: Vec<usize> = n.children[..half].to_vec();
        let left_ids: Vec<usize> = n.children[half..].to_vec();
        place_side(
            arena, idx, cx, cy, &right_ids, 1.0, out, min_x, min_y, max_x, max_y,
        );
        place_side(
            arena, idx, cx, cy, &left_ids, -1.0, out, min_x, min_y, max_x, max_y,
        );
    } else {
        place_side(
            arena,
            idx,
            cx,
            cy,
            &n.children,
            dir,
            out,
            min_x,
            min_y,
            max_x,
            max_y,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn place_side(
    arena: &[N],
    parent: usize,
    cx: f32,
    cy: f32,
    ids: &[usize],
    dir: f32,
    out: &mut DBox,
    min_x: &mut f32,
    min_y: &mut f32,
    max_x: &mut f32,
    max_y: &mut f32,
) {
    if ids.is_empty() {
        return;
    }
    let total =
        ids.iter().map(|&i| extent(arena, i)).sum::<f32>() + GAP_Y * (ids.len() as f32 - 1.0);
    let mut y = cy - total / 2.0;
    for &c in ids {
        let e = extent(arena, c);
        let ccx = cx + dir * (arena[parent].w / 2.0 + GAP_X + arena[c].w / 2.0);
        let ccy = y + e / 2.0;
        edge(out, cx, cy, arena[parent].w, ccx, ccy, arena[c].w, dir);
        place_stats(arena, c, ccx, ccy, dir, out, min_x, min_y, max_x, max_y);
        y += e + GAP_Y;
    }
}

/// 父到子的连线：从各自矩形靠内的边出发，画成一条二次贝塞尔（采样成折线）
#[allow(clippy::too_many_arguments)]
fn edge(out: &mut DBox, px: f32, py: f32, pw: f32, cx: f32, cy: f32, cw: f32, dir: f32) {
    let x0 = px + dir * pw / 2.0;
    let x1 = cx - dir * cw / 2.0;
    let mid = (x0 + x1) / 2.0;
    let pts: Vec<(f32, f32)> = (0..=12)
        .map(|i| {
            let t = i as f32 / 12.0;
            let u = 1.0 - t;
            let x = u * u * x0 + 2.0 * u * t * mid + t * t * x1;
            let y = u * u * py + 2.0 * u * t * ((py + cy) / 2.0) + t * t * cy;
            (x, y)
        })
        .collect();
    out.shapes.push(DShape {
        pts,
        closed: false,
        dashed: false,
        thick: false,
        fill: false,
    });
}

fn measure_glyph_width(arena: &[N], idx: usize) -> f32 {
    // 文字宽 = 框宽 - 两侧内边距；glyph 只用于居中，不再回算度量
    arena[idx].w - PAD_X * 2.0
}

/// 一行节点定义：`id((圆))` / `((圆))` / `id(胶囊)` / `id[方]` / 纯文本
fn parse_node(t: &str) -> (String, Shape) {
    let s = t.trim();
    // 跳过 id 前缀（字母数字下划线，后面紧跟括号）
    let body = {
        let mut i = 0;
        let chars: Vec<char> = s.chars().collect();
        while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '-')
        {
            i += 1;
        }
        if i > 0 && i < chars.len() && matches!(chars[i], '(' | '[' | ')') {
            s.chars().skip(i).collect::<String>()
        } else {
            s.to_string()
        }
    };
    let b = body.trim();
    for (open, close, shape) in [
        ("((", "))", Shape::Circle),
        ("[", "]", Shape::Rect),
        ("(", ")", Shape::Round),
    ] {
        if let Some(rest) = b.strip_prefix(open) {
            if let Some(text) = rest.strip_suffix(close) {
                let text = text.trim();
                if !text.is_empty() {
                    return (text.to_string(), shape);
                }
            }
        }
    }
    (b.trim().to_string(), Shape::Round)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Metrics;

    fn m() -> Metrics {
        Metrics::default()
    }

    #[test]
    fn indentation_builds_the_tree() {
        let src = "mindmap\n  root((中心))\n    分支一\n      叶子\n    分支二\n";
        let b = layout(src, &m(), 15.0).expect("mindmap 要能排版");
        let texts: Vec<&str> = b.glyphs.iter().map(|g| g.text.as_str()).collect();
        assert_eq!(texts, ["中心", "分支一", "叶子", "分支二"]);
        // 左右分区：至少一个分支在根的左边、一个在右边
        let root_x = b.glyphs[0].x;
        assert!(b.glyphs[1..].iter().any(|g| g.x > root_x));
        assert!(b.glyphs[1..].iter().any(|g| g.x < root_x));
    }

    #[test]
    fn nodes_do_not_overlap_in_a_column() {
        let src = "mindmap\n  root\n    a\n    b\n    c\n";
        let b = layout(src, &m(), 15.0).unwrap();
        let mut ys: Vec<f32> = b.glyphs[1..].iter().map(|g| g.y).collect();
        ys.sort_by(|a, c| a.partial_cmp(c).unwrap());
        assert!(
            ys.windows(2).all(|w| w[1] - w[0] > 8.0),
            "三条支线不能挤在一起：{ys:?}"
        );
    }
}
