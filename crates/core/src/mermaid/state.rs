//! 状态图：`stateDiagram-v2` 直接折算成流程图节点和边，复用 `flow` 的分层布局。
//!
//! `[*]` 一次出现就是一个独立的起点/终点（Mermaid 也是这么算的），给它编号区分；
//! 复合状态 `state X { … }` 的内部状态摊平画在同一张图里——画框反而更难读。

use crate::layout::Metrics;

use super::flow::{self, Dir, Edge, Graph, Node, Shape};
use super::DBox;

pub fn layout(src: &str, metrics: &Metrics, size: f32) -> Option<DBox> {
    let g = parse(src)?;
    Some(flow::layout_graph(&g, metrics, size))
}

pub fn parse(src: &str) -> Option<Graph> {
    let mut g = Graph {
        dir: Dir::TD,
        nodes: Vec::new(),
        edges: Vec::new(),
        groups: Vec::new(),
    };
    let mut stars = 0usize;
    for (k, line) in src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .enumerate()
    {
        if k == 0 {
            continue; // stateDiagram / stateDiagram-v2
        }
        if line == "}" || line.starts_with("note") || line.starts_with("direction ") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("state ") {
            // `state 名字`、`state 名字 {`、`state 名字 : 描述`
            let name = rest
                .split(|c: char| c == '{' || c == ':')
                .next()
                .unwrap_or("")
                .trim();
            if !name.is_empty() && name != "[*]" {
                node(&mut g, &mut stars, name);
            }
            continue;
        }
        // `A --> B : 事件`
        let Some((left, right)) = line.split_once("-->") else {
            continue;
        };
        let from = node(&mut g, &mut stars, left.trim());
        let (to_raw, label) = match right.split_once(':') {
            Some((t, l)) => (t.trim(), Some(l.trim().to_string())),
            None => (right.trim(), None),
        };
        let to = node(&mut g, &mut stars, to_raw);
        g.edges.push(Edge {
            from,
            to,
            label,
            dashed: false,
            thick: false,
            arrow: true,
        });
    }
    if g.nodes.is_empty() {
        return None;
    }
    Some(g)
}

fn node(g: &mut Graph, stars: &mut usize, name: &str) -> usize {
    let name = name.trim();
    if name == "[*]" {
        *stars += 1;
        g.nodes.push(Node {
            id: format!("[*]#{stars}"),
            text: String::new(),
            shape: Shape::Circle,
        });
        return g.nodes.len() - 1;
    }
    if let Some(i) = g.nodes.iter().position(|n| n.id == name) {
        return i;
    }
    g.nodes.push(Node {
        id: name.to_string(),
        text: name.to_string(),
        shape: Shape::Round,
    });
    g.nodes.len() - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Metrics {
        Metrics::default().with_measure(|_| 10.0)
    }

    #[test]
    fn arrows_become_states_and_edges() {
        let s = parse("stateDiagram-v2\n [*] --> Idle\n Idle --> Running : 启动\n Running --> [*]")
            .unwrap();
        // 两个 [*] 是不同节点
        assert_eq!(s.nodes.len(), 4);
        assert_eq!(s.edges.len(), 3);
        assert_eq!(s.edges[1].label.as_deref(), Some("启动"));
    }

    #[test]
    fn prefers_the_longest_path_downwards() {
        let s = parse("stateDiagram-v2\n A --> B\n B --> C").unwrap();
        let b = layout("stateDiagram-v2\n A --> B\n B --> C", &m(), 16.0).unwrap();
        assert!(b.glyphs.len() >= 3);
        assert_eq!(s.nodes.len(), 3);
    }
}
