//! Mermaid flowchart：解析 + 分层布局。

use std::collections::HashMap;

use crate::layout::Metrics;
use crate::model::Style;

use super::{DBox, DGlyph, DShape};

// ---------- 语法树 ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    TD,
    BT,
    LR,
    RL,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// `[文字]`
    Rect,
    /// `(文字)`
    Round,
    /// `{文字}`
    Diamond,
    /// `((文字))`
    Circle,
    /// `>文字]`：旗子/尖角，画成右侧尖的六边形
    Flag,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub text: String,
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    /// 节点下标
    pub from: usize,
    pub to: usize,
    pub label: Option<String>,
    pub dashed: bool,
    pub thick: bool,
    /// `---` 这种没有箭头的连线
    pub arrow: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    pub dir: Dir,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// `subgraph 名字 … end` 的成员（节点下标），画成虚线框
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub members: Vec<usize>,
}

// ---------- 解析 ----------

pub fn parse(src: &str) -> Option<Graph> {
    let mut lines = src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"));
    let head = lines.next()?;
    let dir = parse_head(head)?;

    let mut g = Graph {
        dir,
        nodes: Vec::new(),
        edges: Vec::new(),
        groups: Vec::new(),
    };
    let mut named: HashMap<String, usize> = HashMap::new();
    let mut open: Vec<usize> = Vec::new();
    for line in lines {
        if let Some(rest) = line.strip_prefix("subgraph") {
            g.groups.push(Group {
                name: group_name(rest),
                members: Vec::new(),
            });
            open.push(g.groups.len() - 1);
            continue;
        }
        if line == "end" {
            open.pop();
            continue;
        }
        // 这些是 Mermaid 的装饰性语句，跳过即可
        if [
            "classDef",
            "class ",
            "style ",
            "click ",
            "linkStyle",
            "direction",
        ]
        .iter()
        .any(|k| line.starts_with(k))
        {
            continue;
        }
        for stmt in line.split(';') {
            let stmt = stmt.trim();
            if !stmt.is_empty() {
                parse_statement(stmt, &mut g, &mut named, open.last().copied());
            }
        }
    }
    if g.nodes.is_empty() {
        return None;
    }
    Some(g)
}

fn parse_head(line: &str) -> Option<Dir> {
    let mut it = line.split_whitespace();
    match it.next()? {
        "graph" | "flowchart" => {}
        _ => return None,
    }
    Some(
        match it.next().unwrap_or("TD").to_ascii_uppercase().as_str() {
            "BT" => Dir::BT,
            "LR" => Dir::LR,
            "RL" => Dir::RL,
            _ => Dir::TD,
        },
    )
}

/// 一条语句：`A[文字] --> B(文字) -->|标签| C`
fn parse_statement(
    stmt: &str,
    g: &mut Graph,
    named: &mut HashMap<String, usize>,
    group: Option<usize>,
) {
    let c: Vec<char> = stmt.chars().collect();
    let mut i = 0usize;
    let mut last: Option<usize> = None;
    while i < c.len() {
        i = skip_ws(&c, i);
        if i >= c.len() {
            break;
        }
        if let Some((arrow, dashed, thick, label, len)) = eat_arrow(&c, i) {
            i += len;
            let from = match last {
                Some(x) => x,
                // 边上没有起点，说明这行是非 flow 语法，整行丢掉
                None => return,
            };
            i = skip_ws(&c, i);
            let label = match label {
                Some(t) => Some(t),
                None => eat_label(&c, &mut i),
            };
            i = skip_ws(&c, i);
            match eat_node(&c, &mut i, g, named, group) {
                Some(to) => {
                    g.edges.push(Edge {
                        from,
                        to,
                        label,
                        dashed,
                        thick,
                        arrow,
                    });
                    last = Some(to);
                }
                None => return,
            }
        } else if let Some(idx) = eat_node(&c, &mut i, g, named, group) {
            last = Some(idx);
        } else {
            // 认不出的东西：跳过这个 token，别把整段语句丢掉
            while i < c.len() && !c[i].is_whitespace() {
                i += 1;
            }
            if i >= c.len() {
                break;
            }
        }
    }
}

fn skip_ws(c: &[char], mut i: usize) -> usize {
    while i < c.len() && c[i].is_whitespace() {
        i += 1;
    }
    i
}

/// 读一个节点（可能只是引用已声明过的 id），返回节点下标
fn eat_node(
    c: &[char],
    i: &mut usize,
    g: &mut Graph,
    named: &mut HashMap<String, usize>,
    group: Option<usize>,
) -> Option<usize> {
    let start = *i;
    let mut id = String::new();
    while *i < c.len() && (c[*i].is_alphanumeric() || c[*i] == '_' || c[*i] == '-') {
        id.push(c[*i]);
        *i += 1;
    }
    if id.is_empty() {
        *i = start;
        return None;
    }
    let shape = match (c.get(*i), c.get(*i + 1)) {
        (Some('('), Some('(')) => {
            *i += 2;
            Some(Shape::Circle)
        }
        (Some('['), Some('[')) => {
            *i += 2;
            Some(Shape::Rect)
        }
        (Some('('), _) => {
            *i += 1;
            Some(Shape::Round)
        }
        (Some('{'), _) => {
            *i += 1;
            Some(Shape::Diamond)
        }
        (Some('>'), _) => {
            *i += 1;
            Some(Shape::Flag)
        }
        (Some('['), _) => {
            *i += 1;
            Some(Shape::Rect)
        }
        _ => None,
    };
    let mut text = None;
    if let Some(shape) = shape {
        let close = match shape {
            Shape::Circle => vec![')', ')'],
            Shape::Rect => vec![']', ']'],
            Shape::Round => vec![')'],
            Shape::Diamond => vec!['}'],
            Shape::Flag => vec![']'],
        };
        let mut buf = String::new();
        while *i < c.len() {
            if c[*i] == close[0] {
                *i += 1;
                if close.len() > 1 && c.get(*i) == Some(&close[1]) {
                    *i += 1;
                }
                break;
            }
            buf.push(c[*i]);
            *i += 1;
        }
        let t = unquote(&buf);
        text = Some(t);
    }
    let idx = match named.get(&id) {
        Some(&x) => x,
        None => {
            let x = g.nodes.len();
            g.nodes.push(Node {
                id: id.clone(),
                text: id.clone(),
                shape: Shape::Rect,
            });
            named.insert(id.clone(), x);
            x
        }
    };
    if let (Some(t), Some(shape)) = (text, shape) {
        let n = &mut g.nodes[idx];
        if !t.is_empty() {
            n.text = t;
        }
        n.shape = shape;
    }
    if let Some(gi) = group {
        let m = &mut g.groups[gi].members;
        if !m.contains(&idx) {
            m.push(idx);
        }
    }
    Some(idx)
}

/// `subgraph 名字` / `subgraph id["名字"]`
fn group_name(rest: &str) -> String {
    let t = rest.trim();
    match t.find('[') {
        Some(p) => t[p + 1..]
            .trim_end_matches(']')
            .trim()
            .trim_matches('"')
            .to_string(),
        None => t.to_string(),
    }
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    let t = t
        .strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .unwrap_or(t);
    t.replace("<br/>", "\n").replace("<br>", "\n")
}

/// 边的算子。返回 (是否箭头, 是否虚线, 是否加粗, 内联标签, 吃掉的长度)
fn eat_arrow(c: &[char], i: usize) -> Option<(bool, bool, bool, Option<String>, usize)> {
    let rest = &c[i..];
    // 先试固定写法，长的排前面
    let table: &[(&str, bool, bool, bool)] = &[
        ("-.->", true, true, false),
        ("-.-", false, true, false),
        ("==>", true, false, true),
        ("===", false, false, true),
        ("-->", true, false, false),
        ("---", false, false, false),
    ];
    for (pat, arrow, dashed, thick) in table {
        let pat: Vec<char> = pat.chars().collect();
        if rest.starts_with(&pat) {
            return Some((*arrow, *dashed, *thick, None, pat.len()));
        }
    }
    // `-- 文字 -->`：两段横线中间夹文字
    if rest.starts_with(&['-', '-']) {
        let mut j = 2;
        let mut buf = String::new();
        while j + 2 < rest.len() {
            if rest[j] == '-' && rest[j + 1] == '-' && rest[j + 2] == '>' {
                return Some((true, false, false, Some(unquote(&buf)), j + 3));
            }
            buf.push(rest[j]);
            j += 1;
        }
    }
    None
}

/// `-->|标签|` 里的标签
fn eat_label(c: &[char], i: &mut usize) -> Option<String> {
    if c.get(*i) != Some(&'|') {
        return None;
    }
    *i += 1;
    let mut buf = String::new();
    while *i < c.len() {
        if c[*i] == '|' {
            *i += 1;
            return Some(unquote(&buf));
        }
        buf.push(c[*i]);
        *i += 1;
    }
    None
}

const PAD_X: f32 = 14.0;
const PAD_Y: f32 = 9.0;
const GAP_B: f32 = 26.0; // 同层节点间距
const GAP_A: f32 = 42.0; // 层间距
const LINE_RATIO: f32 = 1.45;

pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    let g = parse(src)?;
    Some(layout_graph(&g, metrics, size))
}

/// DFS 找回边（回到递归栈里的节点）：分层时跳过它们，图里有环也能收敛
fn back_edges(n: usize, edges: &[Edge]) -> Vec<bool> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, e) in edges.iter().enumerate() {
        adj[e.from].push(i);
    }
    let mut state = vec![0u8; n]; // 0 未访 1 在栈上 2 已完成
    let mut back = vec![false; edges.len()];
    for s in 0..n {
        if state[s] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(s, 0)];
        state[s] = 1;
        while let Some(&(u, k)) = stack.last() {
            if k < adj[u].len() {
                stack.last_mut().unwrap().1 = k + 1;
                let ei = adj[u][k];
                let v = edges[ei].to;
                match state[v] {
                    0 => {
                        state[v] = 1;
                        stack.push((v, 0));
                    }
                    1 => back[ei] = true,
                    _ => {}
                }
            } else {
                state[u] = 2;
                stack.pop();
            }
        }
    }
    back
}

pub fn layout_graph(g: &Graph, metrics: &Metrics, size: f32) -> DBox {
    let scale = size / metrics.font_size.max(1.0);
    let measure = |s: &str| -> f32 {
        s.chars()
            .map(|c| metrics.char_width(c, Style::PLAIN, scale))
            .sum()
    };
    let line_h = size * LINE_RATIO;
    let vertical = matches!(g.dir, Dir::TD | Dir::BT);

    // 1. 节点尺寸：文本按行拆，宽取最宽那行
    let dims: Vec<(f32, f32, Vec<String>)> = g
        .nodes
        .iter()
        .map(|n| {
            let lines: Vec<String> = n.text.split('\n').map(|s| s.to_string()).collect();
            let tw = lines.iter().map(|l| measure(l)).fold(0.0f32, f32::max);
            let mut w = tw + PAD_X * 2.0;
            let mut h = lines.len() as f32 * line_h + PAD_Y * 2.0;
            // 菱形里的文字要留出四条斜边的位置，否则字会压线
            if n.shape == Shape::Diamond {
                w *= 1.35;
                h *= 1.5;
            } else if n.shape == Shape::Circle {
                let d = w.max(h);
                w = d;
                h = d;
            } else if n.shape == Shape::Flag {
                w += PAD_Y * 1.5;
            }
            // 主轴 / 副轴上的占位（垂直图里层沿 y 走）
            if vertical {
                (h, w, lines)
            } else {
                (w, h, lines)
            }
        })
        .collect();

    // 2. 分层：先剔掉回边（状态图常有环，环上直推最长路径会把层号抬到 n 层，
    //    节点全挤到最后几层），剩下的 DAG 上跑最长路径
    let n = g.nodes.len();
    let back = back_edges(n, &g.edges);
    let mut layer = vec![0usize; n];
    for _ in 0..n {
        let mut changed = false;
        for (i, e) in g.edges.iter().enumerate() {
            if back[i] {
                continue;
            }
            if layer[e.to] < layer[e.from] + 1 {
                layer[e.to] = layer[e.from] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let depth = layer.iter().copied().max().unwrap_or(0) + 1;
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); depth];
    // 按层号收集；层内保持出现顺序，图的读法就自然从上到下、从左到右
    for (i, &l) in layer.iter().enumerate() {
        rows[l].push(i);
    }
    // BT / RL 把层序倒过来，就等价于从下往上画，不用镜像坐标
    if matches!(g.dir, Dir::BT | Dir::RL) {
        rows.reverse();
    }
    rows.retain(|r| !r.is_empty());

    // 3. 摆位：主轴累加层厚，副轴层内居中
    let mut a_of = vec![0.0f32; n];
    let mut b_of = vec![0.0f32; n];
    let mut a_cursor = 0.0f32;
    let mut total_b = 0.0f32;
    for row in &rows {
        let thick = row.iter().map(|&i| dims[i].0).fold(0.0f32, f32::max);
        let wide = row
            .iter()
            .enumerate()
            .map(|(k, &i)| dims[i].1 + if k > 0 { GAP_B } else { 0.0 })
            .sum::<f32>();
        total_b = total_b.max(wide);
        let mut b_cursor = 0.0f32;
        for &i in row {
            a_of[i] = a_cursor;
            b_of[i] = b_cursor;
            b_cursor += dims[i].1 + GAP_B;
        }
        a_cursor += thick + GAP_A;
    }
    let total_a = (a_cursor - GAP_A).max(0.0);
    // 整层居中到公共宽度
    for row in &rows {
        let wide: f32 = row
            .iter()
            .enumerate()
            .map(|(k, &i)| dims[i].1 + if k > 0 { GAP_B } else { 0.0 })
            .sum();
        let off = (total_b - wide) * 0.5;
        for &i in row {
            b_of[i] += off;
        }
    }

    // 主轴/副轴 → 画布坐标
    let coord = |a: f32, b: f32| -> (f32, f32) { if vertical { (b, a) } else { (a, b) } };
    let (w, h) = if vertical {
        (total_b, total_a)
    } else {
        (total_a, total_b)
    };

    let mut out = DBox {
        w: w + 1.0,
        h: h + 1.0,
        shapes: Vec::new(),
        glyphs: Vec::new(),
    };

    // 3.5 分组框：按成员包围盒外扩；嵌套组按声明顺序逐层再外扩一圈。
    // 框会伸到画布左上外面，所以先记下来，等整张图画完统一平移
    let mut group_rects: Vec<(f32, f32, f32, f32, String)> = Vec::new();
    for (k, grp) in g.groups.iter().enumerate() {
        if grp.members.is_empty() {
            continue;
        }
        let pad = 12.0 + 8.0 * k as f32;
        let (mut a0, mut a1) = (f32::MAX, f32::MIN);
        let (mut b0, mut b1) = (f32::MAX, f32::MIN);
        for &i in &grp.members {
            a0 = a0.min(a_of[i]);
            a1 = a1.max(a_of[i] + dims[i].0);
            b0 = b0.min(b_of[i]);
            b1 = b1.max(b_of[i] + dims[i].1);
        }
        let (x0, y0) = coord(a0 - pad, b0 - pad);
        let (x1, y1) = coord(a1 + pad, b1 + pad + line_h * 1.2);
        let (x, y) = (x0.min(x1), y0.min(y1));
        group_rects.push((x, y, (x1 - x0).abs(), (y1 - y0).abs(), grp.name.clone()));
    }

    // 4. 节点轮廓 + 文字
    for (i, node) in g.nodes.iter().enumerate() {
        let (da, db, lines) = &dims[i];
        let (x, y) = coord(a_of[i], b_of[i]);
        let (nw, nh) = if vertical { (*db, *da) } else { (*da, *db) };
        out.shapes.push(DShape {
            pts: outline(node.shape, x, y, nw, nh),
            closed: true,
            dashed: false,
            thick: false,
            fill: false,
        });
        // 文字：垂直居中，逐行铺
        let text_top = y + (nh - lines.len() as f32 * line_h) * 0.5;
        for (k, line) in lines.iter().enumerate() {
            let tw = measure(line);
            out.glyphs.push(DGlyph {
                x: x + (nw - tw) * 0.5,
                // 基线 ≈ 行底 - 下沉量
                y: text_top + k as f32 * line_h + line_h * 0.78,
                text: line.clone(),
                size,
                bold: false,
            });
        }
    }

    // 5. 边：主轴方向「出 → 中间 → 进」的正交折线
    for e in &g.edges {
        let (fa, fb, fwa, fwb) = (a_of[e.from], b_of[e.from], dims[e.from].0, dims[e.from].1);
        let (ta, tb, twa, twb) = (a_of[e.to], b_of[e.to], dims[e.to].0, dims[e.to].1);
        let f_center = fb + fwb * 0.5;
        let t_center = tb + twb * 0.5;
        let mut pts: Vec<(f32, f32)> = Vec::new();
        if ta > fa + fwa + 1.0 {
            // 正向、隔层：先看中间层有没有节点横在直线上。
            // 有的话不能从半空直接横穿——那会穿过别人的框，
            // 改成「贴着自己的出口先竖移，绕到挡路那一摞的上边或下边再横穿」
            let lo = f_center.min(t_center);
            let hi = f_center.max(t_center);
            let mut blocked: Option<(f32, f32)> = None;
            for j in 0..n {
                if j == e.from || j == e.to {
                    continue;
                }
                if a_of[j] > fa + fwa + 1.0 && a_of[j] + dims[j].0 < ta - 1.0 {
                    let (j0, j1) = (b_of[j], b_of[j] + dims[j].1);
                    if j1 > lo - 4.0 && j0 < hi + 4.0 {
                        blocked = Some(match blocked {
                            Some((x, y)) => (x.min(j0), y.max(j1)),
                            None => (j0, j1),
                        });
                    }
                }
            }
            pts.push((fa + fwa, f_center));
            match blocked {
                Some((b0, b1)) => {
                    let up = b0 - 18.0;
                    let down = b1 + 18.0;
                    let cost = |y: f32| (y - f_center).abs() + (y - t_center).abs();
                    let lane = if cost(up) <= cost(down) { up } else { down };
                    let out_x = fa + fwa + (ta - fa - fwa).min(18.0) * 0.5;
                    let in_x = ta - (ta - fa - fwa).min(18.0) * 0.5;
                    pts.push((out_x, f_center));
                    pts.push((out_x, lane));
                    pts.push((in_x, lane));
                    pts.push((in_x, t_center));
                    pts.push((ta, t_center));
                }
                None => {
                    let mid = (fa + fwa + ta) * 0.5;
                    pts.push((mid, f_center));
                    pts.push((mid, t_center));
                    pts.push((ta, t_center));
                }
            }
        } else if ta + twa + 1.0 < fa {
            // 反向：直接斜插
            pts.push((fa, f_center));
            pts.push((ta + twa, t_center));
        } else {
            // 同层：从一侧绕过去
            let left = fb.min(tb);
            let right = (fb + fwb).max(tb + twb);
            let go_left = fb > tb;
            let lane = if go_left { left - 16.0 } else { right + 16.0 };
            let fx = if go_left { fb } else { fb + fwb };
            let tx = if go_left { tb + twb } else { tb };
            pts.push((fx, f_center));
            pts.push((lane, f_center));
            pts.push((lane, t_center));
            pts.push((tx, t_center));
        }
        // 先换到画布坐标，再在画布上收线头、摆箭头——
        // 顺序反过来会让箭头三角落在「层坐标」里，整片飞出去
        let mut pts: Vec<(f32, f32)> = pts.iter().map(|&(a, b)| coord(a, b)).collect();
        let mut head_shape = None;
        if e.arrow && pts.len() >= 2 {
            let (x1, y1) = pts[pts.len() - 2];
            let (x2, y2) = pts[pts.len() - 1];
            let dx = x2 - x1;
            let dy = y2 - y1;
            let len = (dx * dx + dy * dy).sqrt().max(0.001);
            let (ux, uy) = (dx / len, dy / len);
            let head = size * 0.62;
            let last = pts.len() - 1;
            pts[last] = (x2 - ux * head * 0.85, y2 - uy * head * 0.85);
            let base = pts[last];
            let (px, py) = (-uy, ux);
            let half = head * 0.46;
            head_shape = Some(DShape {
                pts: vec![
                    (x2, y2),
                    (base.0 + px * half, base.1 + py * half),
                    (base.0 - px * half, base.1 - py * half),
                ],
                closed: true,
                dashed: false,
                thick: false,
                fill: true,
            });
        }
        let line_idx = out.shapes.len();
        out.shapes.push(DShape {
            pts,
            closed: false,
            dashed: e.dashed,
            thick: e.thick,
            fill: false,
        });
        if let Some(h) = head_shape {
            out.shapes.push(h);
        }
        // 边上的文字摆在中段
        if let Some(lab) = &e.label {
            let tw = measure(lab);
            let mp = label_point(&out.shapes[line_idx].pts);
            let s = size * 0.82;
            out.glyphs.push(DGlyph {
                x: mp.0 - tw * 0.5,
                y: mp.1 - size * 0.25,
                text: lab.clone(),
                size: s,
                bold: false,
            });
        }
    }

    // 6. 分组框：整幅图先按框向外平移（框可能伸到左上外面），再补画框与组名
    if let Some((min_x, min_y)) = group_rects
        .iter()
        .map(|(x, y, _, _, _)| (*x, *y))
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)))
    {
        let (dx, dy) = (min_x.min(0.0), min_y.min(0.0));
        if dx < 0.0 || dy < 0.0 {
            for s in &mut out.shapes {
                for p in &mut s.pts {
                    p.0 -= dx;
                    p.1 -= dy;
                }
            }
            for g in &mut out.glyphs {
                g.x -= dx;
                g.y -= dy;
            }
            out.w -= dx;
            out.h -= dy;
            for r in &mut group_rects {
                r.0 -= dx;
                r.1 -= dy;
            }
        }
    }
    for (x, y, bw, bh, name) in group_rects {
        out.shapes.push(DShape {
            pts: vec![(x, y), (x + bw, y), (x + bw, y + bh), (x, y + bh)],
            closed: true,
            dashed: true,
            thick: false,
            fill: false,
        });
        if !name.is_empty() {
            out.glyphs.push(DGlyph {
                x: x + 6.0,
                y: y + line_h * 0.85,
                text: name,
                size: size * 0.88,
                bold: false,
            });
        }
    }

    out
}

fn label_point(pts: &[(f32, f32)]) -> (f32, f32) {
    // 标签要贴在「离目标最近的那段长线」中间：直接取整条折线中点，
    // 跨层边会把字压在中间层的节点上
    for w in pts.windows(2).rev() {
        let (a, b) = (w[0], w[1]);
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if len >= 18.0 {
            return ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
        }
    }
    pts.last().copied().unwrap_or((0.0, 0.0))
}

/// 各形状的外轮廓（顺时针一圈）
pub(crate) fn outline(shape: Shape, x: f32, y: f32, w: f32, h: f32) -> Vec<(f32, f32)> {
    match shape {
        Shape::Rect => vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
        Shape::Round => {
            // 圆角用八边形近似：纯矩形在视觉上分不清圆角和直角，但两角各切一刀就够了
            let r = (h * 0.28).min(w * 0.28);
            vec![
                (x + r, y),
                (x + w - r, y),
                (x + w, y + r),
                (x + w, y + h - r),
                (x + w - r, y + h),
                (x + r, y + h),
                (x, y + h - r),
                (x, y + r),
            ]
        }
        Shape::Diamond => vec![
            (x + w * 0.5, y),
            (x + w, y + h * 0.5),
            (x + w * 0.5, y + h),
            (x, y + h * 0.5),
        ],
        Shape::Circle => {
            // 用 20 边形逼近圆；再细分也看不出差别，还多出一堆绘制项
            let (cx, cy) = (x + w * 0.5, y + h * 0.5);
            let (rx, ry) = (w * 0.5, h * 0.5);
            (0..20)
                .map(|k| {
                    let t = k as f32 / 20.0 * std::f32::consts::TAU;
                    (cx + rx * t.cos(), cy + ry * t.sin())
                })
                .collect()
        }
        Shape::Flag => {
            let t = h * 0.5;
            vec![
                (x, y),
                (x + w - t, y),
                (x + w, y + h * 0.5),
                (x + w - t, y + h),
                (x, y + h),
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Metrics {
        Metrics::default().with_measure(|_| 10.0)
    }

    #[test]
    fn parses_head_nodes_and_edges() {
        let g = parse("graph LR\n  A[开始] --> B{判断}\n  B -->|是| C(结束)\n  B -.-> D((圆))")
            .unwrap();
        assert_eq!(g.dir, Dir::LR);
        assert_eq!(g.nodes.len(), 4);
        assert_eq!(g.nodes[0].text, "开始");
        assert_eq!(g.nodes[1].shape, Shape::Diamond);
        assert_eq!(g.nodes[2].shape, Shape::Round);
        assert_eq!(g.nodes[3].shape, Shape::Circle);
        assert_eq!(g.edges.len(), 3);
        assert_eq!(g.edges[1].label.as_deref(), Some("是"));
        assert!(g.edges[2].dashed);
    }

    #[test]
    fn node_reuse_updates_text_but_not_duplicates() {
        let g = parse("graph TD\n  A --> B\n  A[后来才起名] --> B").unwrap();
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.nodes[0].text, "后来才起名");
    }

    #[test]
    fn rejects_non_graph_source() {
        assert!(parse("hello world").is_none());
        assert!(parse("sequenceDiagram\n A->>B: hi").is_none());
    }

    #[test]
    fn layering_puts_children_below_parents() {
        let g = parse("graph TD\n A --> B\n A --> C\n B --> D").unwrap();
        let b = layout_graph(&g, &m(), 16.0);
        // A 在最上、D 在最下：比较它们的字形基线
        let y_of = |t: &str| b.glyphs.iter().find(|g| g.text == t).map(|g| g.y).unwrap();
        assert!(y_of("A") < y_of("B"));
        assert!(y_of("B") < y_of("D"));
        // B 和 C 同层
        assert!((y_of("B") - y_of("C")).abs() < 0.01);
    }

    #[test]
    fn edges_start_on_the_node_border() {
        let g = parse("graph TD\n A --> B").unwrap();
        let b = layout_graph(&g, &m(), 16.0);
        // 边是第二个矩形之后的第一条开放折线
        let line = b.shapes.iter().find(|s| !s.closed).expect("没有边");
        assert_eq!(line.pts.len(), 4);
        // 起点应当落在 A 的下边框上：x 在 A 的范围内
        let a = b.shapes.iter().find(|s| s.closed).unwrap();
        let (ax0, ax1) = (
            a.pts.iter().map(|p| p.0).fold(f32::MAX, f32::min),
            a.pts.iter().map(|p| p.0).fold(f32::MIN, f32::max),
        );
        assert!(line.pts[0].0 >= ax0 - 0.01 && line.pts[0].0 <= ax1 + 0.01);
    }

    #[test]
    fn arrow_head_is_drawn_for_arrow_edges_only() {
        let g = parse("graph TD\n A --> B\n B --- C").unwrap();
        let b = layout_graph(&g, &m(), 16.0);
        // 三个节点 + 一条箭头三角 = 4 个闭合形；`---` 那条没有箭头，只出开放折线
        let closed = b.shapes.iter().filter(|s| s.closed).count();
        assert_eq!(closed, 4);
        let open = b.shapes.iter().filter(|s| !s.closed).count();
        assert_eq!(open, 2);
    }

    #[test]
    fn lr_graph_is_wider_than_tall() {
        let g = parse("graph LR\n A --> B --> C").unwrap();
        let b = layout_graph(&g, &m(), 16.0);
        assert!(b.w > b.h);
    }

    #[test]
    fn bt_reverses_the_layer_order() {
        let g = parse("graph BT\n A --> B").unwrap();
        let b = layout_graph(&g, &m(), 16.0);
        let y_of = |t: &str| b.glyphs.iter().find(|g| g.text == t).map(|g| g.y).unwrap();
        // BT：B 应该在上，A 在下
        assert!(y_of("B") < y_of("A"));
    }

    #[test]
    fn edge_label_sits_on_the_last_long_segment() {
        let g =
            parse("graph LR\n K{检查} -->|失败| R[重试]\n K -->|通过| T[完成]\n R --> T").unwrap();
        let b = layout_graph(&g, &m(), 16.0);
        let find = |t: &str| b.glyphs.iter().find(|g| g.text == t).cloned().unwrap();
        let (fail, pass) = (find("失败"), find("通过"));
        // 两个标签不能挤在同一点（之前就是都用了「整条折线中点」）
        assert!((fail.y - pass.y).abs() > 1.0 || (fail.x - pass.x).abs() > 1.0);
    }

    #[test]
    fn subgraph_members_are_boxed() {
        let g = parse("graph TD\n subgraph 后端\n  A --> B\n end\n C --> A").unwrap();
        assert_eq!(g.groups.len(), 1);
        assert_eq!(g.groups[0].name, "后端");
        assert_eq!(g.groups[0].members.len(), 2);
        // C 在 subgraph 之外，不该进组
        assert_eq!(g.nodes.len(), 3);
        let b = layout_graph(&g, &m(), 16.0);
        let dashed = b.shapes.iter().filter(|s| s.closed && s.dashed).count();
        assert_eq!(dashed, 1);
        // 组框不能伸到画布外面
        let min = b
            .shapes
            .iter()
            .flat_map(|s| s.pts.iter())
            .map(|p| p.0.min(p.1))
            .fold(f32::MAX, f32::min);
        assert!(min >= -0.01, "有坐标落在画布外：{min}");
    }

    #[test]
    fn crossing_edge_routes_around_the_node_in_between() {
        // K -> T 中间隔着 R：线要绕到 R 的上边或下边，不许穿框
        let g = parse("graph LR\n K{检查} --> R[重试]\n R --> T[完成]\n K --> T").unwrap();
        let b = layout_graph(&g, &m(), 16.0);
        // K->T 是最后一条边，形状列表末尾剩「线 + 箭头」
        let shapes = &b.shapes;
        let line = shapes.iter().rev().find(|s| !s.closed).expect("没有边");
        // R 的框（第 2 个节点轮廓）
        let r = shapes[1].clone();
        let (ry0, ry1) = (
            r.pts.iter().map(|p| p.1).fold(f32::MAX, f32::min),
            r.pts.iter().map(|p| p.1).fold(f32::MIN, f32::max),
        );
        let (rx0, rx1) = (
            r.pts.iter().map(|p| p.0).fold(f32::MAX, f32::min),
            r.pts.iter().map(|p| p.0).fold(f32::MIN, f32::max),
        );
        // 任何一段横穿 R 所在的 x 区间时，y 都必须落在 R 的上下之外
        for w in line.pts.windows(2) {
            let (a, c) = (w[0], w[1]);
            let overlaps_x = a.0 < rx1 && c.0 > rx0;
            if overlaps_x && (a.1 - c.1).abs() < 0.01 {
                assert!(
                    a.1 < ry0 - 1.0 || a.1 > ry1 + 1.0,
                    "横段 y={} 穿过了 R 的框 [{}, {}]",
                    a.1,
                    ry0,
                    ry1
                );
            }
        }
    }
}
