//! 代码块的极简着色。
//!
//! 不是完整的语法分析——只按「关键字 / 字符串 / 注释 / 数字 / 类型」做一遍词法扫描，
//! 够让代码块看起来像代码，而且完全在核心层、可单测。
//! 真要精确高亮应该换成 tree-sitter，接口保持不变即可。

use crate::model::Lang;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CodeToken {
    Keyword,
    Str,
    Comment,
    Number,
    Type,
}

pub fn keywords(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::Rust => &[
            "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "match", "if", "else",
            "for", "while", "loop", "return", "use", "mod", "crate", "self", "Self", "where",
            "async", "await", "move", "ref", "const", "static", "type", "dyn", "unsafe", "break",
            "continue", "in", "as", "extern", "true", "false",
        ],
        Lang::Js => &[
            "function",
            "const",
            "let",
            "var",
            "if",
            "else",
            "for",
            "while",
            "return",
            "import",
            "export",
            "from",
            "class",
            "new",
            "await",
            "async",
            "try",
            "catch",
            "finally",
            "throw",
            "typeof",
            "instanceof",
            "this",
            "null",
            "undefined",
            "true",
            "false",
            "of",
            "in",
        ],
        Lang::Python => &[
            "def", "class", "if", "elif", "else", "for", "while", "return", "import", "from", "as",
            "with", "try", "except", "finally", "raise", "lambda", "None", "True", "False", "and",
            "or", "not", "in", "is", "pass", "yield", "async", "await", "global", "nonlocal",
        ],
        Lang::Shell => &[
            "if", "then", "else", "elif", "fi", "for", "while", "do", "done", "case", "esac",
            "function", "return", "export", "local", "set",
        ],
        Lang::Other => &[],
    }
}

fn hash_is_comment(lang: Option<Lang>) -> bool {
    matches!(
        lang,
        Some(Lang::Python) | Some(Lang::Shell) | Some(Lang::Other)
    )
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn push(out: &mut Vec<(usize, usize, CodeToken)>, start: usize, end: usize, t: CodeToken) {
    if end <= start {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.2 == t && last.1 == start {
            last.1 = end;
            return;
        }
    }
    out.push((start, end, t));
}

/// 返回「需要着色的区间」，未覆盖的部分按普通代码色渲染。
pub fn code_tokens(lang: Option<Lang>, text: &str) -> Vec<(usize, usize, CodeToken)> {
    let kw = lang.map(keywords).unwrap_or(&[]);
    let hash_comment = hash_is_comment(lang);
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut block_comment_from: Option<usize> = None;

    while i < text.len() {
        if let Some(start) = block_comment_from {
            match text[i..].find("*/") {
                Some(p) => {
                    let end = i + p + 2;
                    push(&mut out, start, end, CodeToken::Comment);
                    i = end;
                    block_comment_from = None;
                }
                None => {
                    push(&mut out, start, text.len(), CodeToken::Comment);
                    i = text.len();
                }
            }
            continue;
        }

        let rest = &text[i..];
        let c = rest.chars().next().unwrap();

        if rest.starts_with("//") || (hash_comment && c == '#') {
            let end = rest.find('\n').map(|p| i + p).unwrap_or(text.len());
            push(&mut out, i, end, CodeToken::Comment);
            i = end;
            continue;
        }
        if rest.starts_with("/*") {
            block_comment_from = Some(i);
            i += 2;
            continue;
        }
        if c == '"' || c == '\'' || c == '`' {
            let quote = c;
            let mut j = i + c.len_utf8();
            let mut escaped = false;
            while j < text.len() {
                let ch = text[j..].chars().next().unwrap();
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == quote {
                    j += ch.len_utf8();
                    break;
                } else if ch == '\n' && quote != '`' {
                    break;
                }
                j += ch.len_utf8();
            }
            push(&mut out, i, j, CodeToken::Str);
            i = j;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            let mut seen_dot = false;
            while j < text.len() {
                let ch = text[j..].chars().next().unwrap();
                let ok = ch.is_ascii_digit()
                    || ch == '_'
                    || ch == 'x'
                    || ch == 'X'
                    || ch.is_ascii_hexdigit()
                    || (ch == '.' && !seen_dot);
                if !ok {
                    break;
                }
                if ch == '.' {
                    seen_dot = true;
                }
                j += ch.len_utf8();
            }
            push(&mut out, i, j, CodeToken::Number);
            i = j;
            continue;
        }
        if is_ident_start(c) {
            let mut j = i;
            while j < text.len() {
                let ch = text[j..].chars().next().unwrap();
                if !is_ident_char(ch) {
                    break;
                }
                j += ch.len_utf8();
            }
            let word = &text[i..j];
            if kw.contains(&word) {
                push(&mut out, i, j, CodeToken::Keyword);
            } else if c.is_uppercase() {
                push(&mut out, i, j, CodeToken::Type);
            }
            i = j;
            continue;
        }
        i += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(lang: Option<Lang>, src: &str) -> Vec<(String, CodeToken)> {
        code_tokens(lang, src)
            .into_iter()
            .map(|(s, e, t)| (src[s..e].to_string(), t))
            .collect()
    }

    #[test]
    fn rust_keywords_numbers_comments() {
        let src = "fn main() {\n    let x = 42; // 注释\n}";
        let got = kinds(Some(Lang::Rust), src);
        assert!(got.contains(&("fn".to_string(), CodeToken::Keyword)));
        assert!(got.contains(&("let".to_string(), CodeToken::Keyword)));
        assert!(got.contains(&("42".to_string(), CodeToken::Number)));
        assert!(got.contains(&("// 注释".to_string(), CodeToken::Comment)));
        // main / x 不是关键字，也不该被当成类型
        assert!(!got.iter().any(|(w, _)| w == "main"));
    }

    #[test]
    fn python_hash_comment() {
        let got = kinds(Some(Lang::Python), "def f():\n    # 注释\n    return 1");
        assert!(got.contains(&("def".to_string(), CodeToken::Keyword)));
        assert!(got.contains(&("# 注释".to_string(), CodeToken::Comment)));
        assert!(got.contains(&("1".to_string(), CodeToken::Number)));
    }

    #[test]
    fn strings_and_escapes() {
        let got = kinds(Some(Lang::Rust), r#"let s = "a\"b";"#);
        assert!(got.contains(&(r#""a\"b""#.to_string(), CodeToken::Str)));
    }

    #[test]
    fn unclosed_string_stops_at_newline() {
        let got = kinds(Some(Lang::Rust), "let s = \"abc\nlet t = 1;");
        assert_eq!(got[1].0, "\"abc");
        assert!(got.iter().any(|(w, t)| w == "1" && *t == CodeToken::Number));
    }
}
