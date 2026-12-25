//! 「关于」页底部那块更新日志：读的是仓库里的 `docs/CHANGELOG.md`，**编进二进制**。
//!
//! 为什么不跟 DbGlass 一样从 release 清单里拿：MarkDocs 的清单
//! （`latest.json` / schema 1）只有版本号、日期和资产地址，没有一段可读的更新说明；
//! 而为这件事去改发布清单 schema、让 CI 把说明塞进去，牵动的是发布链路——
//! 这里只要「装这一版会带来什么」，仓库里那份手写的 CHANGELOG 就是唯一可信来源。
//! `include_str!` 编译期读进来（不是运行时读文件：装机后 `docs/` 根本不在安装包里），
//! 代价是几十 KB 的只读常量，换来「断网也能说清这一版改了什么」。
//!
//! 只认三种行：`## 0.3.1（2026-12-24）` 版本标题、`**分组**`、`- 条目`；
//! 其余（引言、空行、缩进的续行）当普通文字，原样排出来。

/// 仓库里的中文更新记录（`docs/CHANGELOG.md`）。路径相对于本文件。
pub const EMBEDDED: &str = include_str!("../../../docs/CHANGELOG.md");

/// 一段更新日志里的一行
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// `**0.3.0 的缺陷修补**` 这种分组小标题
    Group(String),
    /// `- ...` 条目
    Bullet(String),
    /// 普通文字（引言、续行）
    Text(String),
}

/// 一个版本的那一节
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub version: String,
    /// 括号里的日期，例如 `2026-12-24`；标题里没写就没有
    pub date: Option<String>,
    pub lines: Vec<Line>,
}

impl Section {
    /// 「复制」按钮写进剪贴板的那段：版本 + 日期一行，下面是条目与分组，不加 Markdown 记号。
    pub fn plain_text(&self) -> String {
        let mut out = match &self.date {
            Some(date) => format!("{}  {date}\n", self.version),
            None => format!("{}\n", self.version),
        };
        for line in &self.lines {
            match line {
                Line::Group(g) => out.push_str(&format!("\n{g}\n")),
                Line::Bullet(b) => out.push_str(&format!("• {b}\n")),
                Line::Text(t) => out.push_str(&format!("{t}\n")),
            }
        }
        out.trim_end().to_string()
    }
}

/// 找某个版本的那一节：先按版本号精确匹配，找不到再退回最新的一节。
///
/// 「有新版本等着装」时传新版本号——那一版可能还没写进 CHANGELOG（先打 tag 后补日志），
/// 这时显示手上这一版比空着强：至少不是一段空白卡片。
pub fn section_for(version: &str) -> Option<Section> {
    let sections = sections();
    sections
        .iter()
        .find(|s| s.version == version)
        .or_else(|| sections.first())
        .cloned()
}

/// 全部版本（文件里从新到旧的顺序）
pub fn sections() -> Vec<Section> {
    parse(EMBEDDED)
}

/// 一行里的 `**粗体**` 标记：整行只有粗体时是一行分组标题，
/// 粗体后面还跟着正文（`**0.3.0 的缺陷修补**：一个崩溃风险…`）时拆成
/// 「标题 + 一段正文」两行——手写 CHANGELOG 里最常见的写法就是这种。
///
/// 其余位置（条目中间）的 `**` 直接去掉：这一页不做行内混排，
/// 留着记号比少一层强调更难看。
fn push_marked(section: &mut Section, text: &str) {
    let Some(rest) = text.strip_prefix("**") else {
        section.lines.push(Line::Text(strip_marks(text)));
        return;
    };
    let Some(end) = rest.find("**") else {
        section.lines.push(Line::Text(strip_marks(text)));
        return;
    };
    let title = rest[..end].trim();
    if !title.is_empty() {
        section.lines.push(Line::Group(title.to_string()));
    }
    let tail = rest[end + 2..].trim_start_matches(['：', ':']).trim();
    if !tail.is_empty() {
        section.lines.push(Line::Text(strip_marks(tail)));
    }
}

/// 去掉行内的 `**` 记号（成对与否都去，宁可少一层强调，也不让用户看见星号）
fn strip_marks(text: &str) -> String {
    text.replace("**", "").trim().to_string()
}

/// 解析：`## 版本（日期）` 起一节，到下一个 `##` / `#` 为止。
///
/// 标题括号里是日期，全角 `（）` 与半角 `()` 都认——手写文档里这两种都出现过。
fn parse(text: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("## ") {
            let (version, date) = split_heading(rest);
            out.push(Section {
                version,
                date,
                lines: Vec::new(),
            });
            continue;
        }
        // 一级标题（`# 更新记录`）与两条以上的 `###` 都不属于任何一节
        if line.starts_with("# ") {
            continue;
        }
        let Some(section) = out.last_mut() else {
            continue;
        };
        if line.is_empty() {
            continue;
        }
        if let Some(item) = line.strip_prefix("- ") {
            // 条目内部的粗体只去记号，不拆行：条目一旦拆开就不再像一条了
            section.lines.push(Line::Bullet(strip_marks(item)));
        } else {
            push_marked(section, line);
        }
    }
    out.retain(|s| !s.version.is_empty() && !s.lines.is_empty());
    out
}

/// `0.3.1（2026-12-24）` → `("0.3.1", Some("2026-12-24"))`
fn split_heading(text: &str) -> (String, Option<String>) {
    let open = text.find(['（', '(']);
    let Some(open) = open else {
        return (text.trim().to_string(), None);
    };
    let version = text[..open].trim().to_string();
    let rest = &text[open..];
    let date = rest
        .trim_start_matches(['（', '('])
        .trim_end_matches(['）', ')'])
        .trim();
    let date = if date.is_empty() {
        None
    } else {
        Some(date.to_string())
    };
    (version, date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_changelog_parses_into_sections() {
        let s = sections();
        assert!(
            s.len() > 1,
            "仓库里的 CHANGELOG 应该有多节，实际 {}",
            s.len()
        );
        // 每节都得有版本号，且第一个字符是数字（别把 `# 更新记录` 后面的引言切成版本）
        for sec in &s {
            assert!(
                sec.version
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit()),
                "版本号不成形：{}",
                sec.version
            );
            assert!(!sec.lines.is_empty(), "{} 这一节没有内容", sec.version);
        }
        // 从新到旧：第一节不比最后一节旧
        let first = &s[0].version;
        let last = &s[s.len() - 1].version;
        assert_eq!(
            crate::update::compare_versions(first, last),
            std::cmp::Ordering::Greater,
            "第一节 {first} 应该比最后一节 {last} 新"
        );
    }

    #[test]
    fn current_build_version_has_notes() {
        // 版本号 bump 了却没写更新日志，这一条当场红：关于页不该空着
        let sec = section_for(env!("CARGO_PKG_VERSION"));
        assert!(
            sec.is_some(),
            "docs/CHANGELOG.md 里没有 {} 这一节",
            env!("CARGO_PKG_VERSION")
        );
    }

    #[test]
    fn heading_splits_version_and_date() {
        assert_eq!(
            split_heading("0.3.1（2026-12-24）"),
            ("0.3.1".to_string(), Some("2026-12-24".to_string()))
        );
        assert_eq!(
            split_heading("0.2.0 (2025-11-01)"),
            ("0.2.0".to_string(), Some("2025-11-01".to_string()))
        );
        assert_eq!(split_heading("0.1.0"), ("0.1.0".to_string(), None));
    }

    #[test]
    fn unknown_version_falls_back_to_newest() {
        let sec = section_for("99.99.99").expect("退回最新一节");
        assert_eq!(sec.version, sections()[0].version);
    }

    #[test]
    fn bold_lead_becomes_group_then_text() {
        let parsed = parse(
            "## 0.1.0（2025-01-01）\n\n**修了三处问题**：崩溃、粘贴、撤销。\n\n- **剪贴板**：偏移校验了。\n",
        );
        assert_eq!(parsed.len(), 1);
        assert_eq!(
            parsed[0].lines,
            vec![
                Line::Group("修了三处问题".to_string()),
                Line::Text("崩溃、粘贴、撤销。".to_string()),
                Line::Bullet("剪贴板：偏移校验了。".to_string()),
            ]
        );
    }

    #[test]
    fn no_asterisks_reach_the_screen() {
        // 整份文档渲出来的每一行都不该带 `**`：这一页不做行内混排
        for sec in sections() {
            for line in &sec.lines {
                let text = match line {
                    Line::Group(t) | Line::Bullet(t) | Line::Text(t) => t,
                };
                assert!(!text.contains("**"), "{} 里还有记号：{text}", sec.version);
            }
        }
    }

    #[test]
    fn copy_text_has_no_markdown_marks() {
        let sec = Section {
            version: "0.1.0".to_string(),
            date: Some("2025-01-01".to_string()),
            lines: vec![
                Line::Group("小标题".to_string()),
                Line::Bullet("第一条".to_string()),
            ],
        };
        assert_eq!(sec.plain_text(), "0.1.0  2025-01-01\n\n小标题\n• 第一条");
    }
}
