//! 文本变换：大小写、全半角、空白与行序。纯函数，作用在选区文本上。

/// 一种变换。菜单里的一项对应这里的一个值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    Upper,
    Lower,
    /// ASCII 可见字符转全角（空格不动）
    FullWidth,
    /// 全角 ASCII 与全角空格转半角
    HalfWidth,
    /// 行内连续空格压成一个、去行尾空白；缩进保留
    TrimSpaces,
    /// 行按字典序排序，缩进与行内空白原样
    SortLines,
    ReverseLines,
}

pub fn apply(text: &str, t: Transform) -> String {
    match t {
        Transform::Upper => text.to_uppercase(),
        Transform::Lower => text.to_lowercase(),
        Transform::FullWidth => wide(text, true),
        Transform::HalfWidth => wide(text, false),
        Transform::TrimSpaces => trim_spaces(text),
        Transform::SortLines => sort_lines(text, false),
        Transform::ReverseLines => sort_lines(text, true),
    }
}

/// 全角 ↔ 半角。按 Unicode 定义动 U+FF01..=U+FF5E 与全角空格，其余（汉字、
/// 中文引号「」『』、《》）不在这个区段，原样保留。
fn wide(text: &str, to_wide: bool) -> String {
    text.chars()
        .map(|c| {
            if to_wide {
                match c {
                    ' ' => ' ',
                    '!'..='~' => char::from_u32(c as u32 - 0x21 + 0xFF01).unwrap_or(c),
                    _ => c,
                }
            } else {
                match c {
                    '\u{3000}' => ' ',
                    '\u{FF01}'..='\u{FF5E}' => {
                        char::from_u32(c as u32 - 0xFF01 + 0x21).unwrap_or(c)
                    }
                    _ => c,
                }
            }
        })
        .collect()
}

/// 压掉行内重复空格、去掉行尾空白；行首缩进（制表符与空格）原样保留。
fn trim_spaces(text: &str) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    for line in text.replace("\r\n", "\n").split('\n') {
        let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
        let (indent, rest) = line.split_at(indent_len);
        let mut s = String::from(indent);
        let mut last_space = false;
        for c in rest.trim_end_matches([' ', '\t']).chars() {
            if c == ' ' || c == '\t' {
                if !last_space && !s.is_empty() {
                    s.push(' ');
                }
                last_space = true;
            } else {
                s.push(c);
                last_space = false;
            }
        }
        out.push(s);
    }
    out.join(eol)
}

/// 行排序：整行按字典序（或反转）重排，缩进跟着行走，不会被当成比较键。
fn sort_lines(text: &str, reverse: bool) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let normalized = text.replace("\r\n", "\n");
    let mut lines: Vec<&str> = normalized.split('\n').collect();
    let trailing = lines.last().is_some_and(|l| l.is_empty());
    if trailing {
        lines.pop();
    }
    if reverse {
        lines.reverse();
    } else {
        lines.sort_by(|a, b| a.trim_start().cmp(b.trim_start()).then(a.cmp(b)));
    }
    let mut s = lines.join(eol);
    if trailing {
        s.push_str(eol);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_round_trips_ascii_only() {
        let src = "ABC 123,中文";
        let wide_s = apply(src, Transform::FullWidth);
        assert_eq!(wide_s, "ＡＢＣ １２３，中文");
        assert_eq!(apply(&wide_s, Transform::HalfWidth), src);
        // 全角空格换回半角空格
        assert_eq!(apply("a　b", Transform::HalfWidth), "a b");
        // 汉字与中文引号不在全角 ASCII 区段，不参与转换
        assert_eq!(apply("「好」", Transform::HalfWidth), "「好」");
        assert_eq!(apply("「好」", Transform::FullWidth), "「好」");
    }

    #[test]
    fn trim_keeps_indent_and_collapses_inner_spaces() {
        assert_eq!(
            apply("  a   b  \n\tc\td  ", Transform::TrimSpaces),
            "  a b\n\tc d"
        );
    }

    #[test]
    fn sort_lines_ignores_indent_when_comparing() {
        assert_eq!(
            apply("- b\n- a\n  - d\n  - c", Transform::SortLines),
            "- a\n- b\n  - c\n  - d"
        );
        assert_eq!(apply("一\n二", Transform::ReverseLines), "二\n一");
    }

    #[test]
    fn trailing_newline_is_preserved() {
        assert_eq!(apply("b\na\n", Transform::SortLines), "a\nb\n");
    }
}
