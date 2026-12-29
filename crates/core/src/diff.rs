//! 磁盘 / 内存两栏对照：按行对齐、标出不同，不做三方合并也不自动取值。
//!
//! 对齐策略是「剥掉公共前后缀，中间按行号并排」。冲突场景多半是局部改动，
//! 这样能让人一眼看到哪几行不一样；不做 LCS——整篇重排的文件并排看本来也没有好答案。

/// 一行在两栏里的状态
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Same,
    Changed,
    OnlyDisk,
    OnlyMem,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    /// 该栏里边有几行里就没有；行号从 1 开始
    pub no: Option<u32>,
    pub text: String,
}

/// 返回 (磁盘栏, 内存栏)，两栏等长、逐行对应。
pub fn side_by_side(disk: &str, mem: &str) -> (Vec<Row>, Vec<Row>) {
    let d: Vec<&str> = disk.lines().map(|l| l.trim_end_matches('\r')).collect();
    let m: Vec<&str> = mem.lines().map(|l| l.trim_end_matches('\r')).collect();

    let mut head = 0usize;
    while head < d.len() && head < m.len() && d[head] == m[head] {
        head += 1;
    }
    let mut tail = 0usize;
    while tail < d.len() - head
        && tail < m.len() - head
        && d[d.len() - 1 - tail] == m[m.len() - 1 - tail]
    {
        tail += 1;
    }

    let mut left = Vec::with_capacity(d.len().max(m.len()));
    let mut right = Vec::with_capacity(d.len().max(m.len()));

    let same = |no: usize, text: &str, left: &mut Vec<Row>, right: &mut Vec<Row>| {
        left.push(Row {
            kind: RowKind::Same,
            no: Some(no as u32),
            text: text.to_string(),
        });
        right.push(Row {
            kind: RowKind::Same,
            no: Some(no as u32),
            text: text.to_string(),
        });
    };

    for (i, line) in d.iter().take(head).enumerate() {
        same(i + 1, line, &mut left, &mut right);
    }

    let d_mid = &d[head..d.len() - tail];
    let m_mid = &m[head..m.len() - tail];
    for i in 0..d_mid.len().max(m_mid.len()) {
        let dl = d_mid.get(i);
        let ml = m_mid.get(i);
        let no_d = (head + i + 1) as u32;
        let no_m = (head + i + 1) as u32;
        match (dl, ml) {
            (Some(a), Some(b)) if a == b => {
                left.push(Row {
                    kind: RowKind::Same,
                    no: Some(no_d),
                    text: a.to_string(),
                });
                right.push(Row {
                    kind: RowKind::Same,
                    no: Some(no_m),
                    text: b.to_string(),
                });
            }
            (Some(a), Some(b2)) => {
                left.push(Row {
                    kind: RowKind::Changed,
                    no: Some(no_d),
                    text: a.to_string(),
                });
                right.push(Row {
                    kind: RowKind::Changed,
                    no: Some(no_m),
                    text: b2.to_string(),
                });
            }
            (Some(a), None) => {
                left.push(Row {
                    kind: RowKind::OnlyDisk,
                    no: Some(no_d),
                    text: a.to_string(),
                });
                right.push(Row {
                    kind: RowKind::OnlyDisk,
                    no: None,
                    text: String::new(),
                });
            }
            (None, Some(b)) => {
                left.push(Row {
                    kind: RowKind::OnlyMem,
                    no: None,
                    text: String::new(),
                });
                right.push(Row {
                    kind: RowKind::OnlyMem,
                    no: Some(no_m),
                    text: b.to_string(),
                });
            }
            (None, None) => break,
        }
    }

    for (i, line) in d[d.len() - tail..].iter().enumerate() {
        let no = d.len() - tail + i + 1;
        same(no, line, &mut left, &mut right);
    }

    (left, right)
}

/// 第一处不同所在的行（1 起）；完全相同返回 None。面板用它把视口滚到差异处。
pub fn first_diff(left: &[Row], right: &[Row]) -> Option<usize> {
    left.iter()
        .zip(right.iter())
        .position(|(a, _)| a.kind != RowKind::Same)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_text_is_all_same() {
        let (l, r) = side_by_side("一\n二\n三\n", "一\n二\n三\n");
        assert_eq!(l.len(), 3);
        assert!(l.iter().all(|x| x.kind == RowKind::Same));
        assert_eq!(first_diff(&l, &r), None);
    }

    #[test]
    fn changed_line_is_marked_on_both_sides() {
        let (l, r) = side_by_side("一\n旧\n三\n", "一\n新\n三\n");
        assert_eq!(l[1].kind, RowKind::Changed);
        assert_eq!(r[1].text, "新");
        assert_eq!(first_diff(&l, &r), Some(1));
    }

    #[test]
    fn extra_lines_show_once_on_their_own_side() {
        let (l, r) = side_by_side("一\n二\n", "一\n二\n三\n四\n");
        assert_eq!(l.len(), 4);
        assert_eq!(l[2].kind, RowKind::OnlyMem);
        assert_eq!(l[2].no, None);
        assert_eq!(r[2].text, "三");
        assert_eq!(r[3].no, Some(4));
    }

    #[test]
    fn inserted_line_in_the_middle_does_not_redo_the_tail() {
        let (l, _) = side_by_side("头\n尾\n", "头\n中间\n尾\n");
        // 尾行被剥成公共后缀，所以只有中间一行不一致
        assert_eq!(l[1].kind, RowKind::OnlyMem);
        assert_eq!(l[2].kind, RowKind::Same);
    }

    #[test]
    fn crlf_and_lf_compare_equal() {
        let (l, _) = side_by_side("一\r\n二\r\n", "一\n二\n");
        assert!(l.iter().all(|x| x.kind == RowKind::Same), "{l:?}");
    }
}
