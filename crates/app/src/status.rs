//! 状态栏右侧的字数与保存状态文案（纯函数，可单测）。
//!
//! 视图层只负责把这些字符串摆进栏里；「本篇多少字、项目共多少字、存没存」
//! 的口径集中在这里，改文案/加指标不用翻渲染代码。

use std::path::Path;

/// 当前文档与项目的字数摘要。
///
/// - `project_words` 为 `Some` 只在探测到 `project.md` 时出现；
/// - 脏状态用 ● 标出来，和标签栏的 ● 一致。
pub fn word_summary(words: usize, project_words: Option<usize>, dirty: bool) -> String {
    // 文案走 `i18n`：切到英文时这里立刻变 "12 words · Saved"
    let state = if dirty {
        format!("● {}", crate::i18n::t("status.dirty"))
    } else {
        crate::i18n::t("status.saved").to_string()
    };
    let n = words.to_string();
    match project_words {
        Some(p) => format!(
            "{} · {state}",
            crate::i18n::fill2(crate::i18n::t("status.words_project"), &n, &p.to_string())
        ),
        None => format!(
            "{} · {state}",
            crate::i18n::fill(crate::i18n::t("status.words"), "n", &n)
        ),
    }
}

/// 只读角标：读与复制照常，但内容不能改，状态栏得说清楚。
pub fn read_only_badge(on: bool) -> Option<String> {
    on.then(|| format!("🔒 {}", crate::i18n::t("status.readonly")))
}

/// 状态栏的「在哪 / 还要读多久」段：当前章节标题 + 预计阅读时长。
///
/// 300 字/分钟是中文默读的常见口径；不足一分钟按一分钟算，免得一直显示「0 分钟」。
pub fn location(heading: Option<&str>, words: usize) -> String {
    let mins = words.div_ceil(300).max(1);
    let time = crate::i18n::fill(crate::i18n::t("status.read_time"), "n", &mins.to_string());
    match heading {
        Some(h) => format!("{} · {time}", clip_hint(h, 18)),
        None => time,
    }
}

/// 状态栏左侧（编辑提示 / 查找替换提示）的容错截断：按字符数截，
/// 避免长路径/长查询把右侧字数挤出窗口。
pub fn clip_hint(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.pop();
        out.push('…');
    }
    out
}

/// 项目字数口径：统计 `root` 下全部 markdown 的 `count_words`。
///
/// 跳过隐藏目录、`target`、`node_modules`（与索引扫描同一套排除规则）；
/// 读失败的文件跳过（正在被别的程序占用是常事），不因一个文件中断统计。
pub fn project_word_count(root: &Path) -> usize {
    let mut files = Vec::new();
    collect_md(root, 0, &mut files);
    let mut total = 0usize;
    for p in files {
        if let Ok(src) = std::fs::read_to_string(&p) {
            total += markdocs_core::index::count_words(&src);
        }
    }
    total
}

fn collect_md(dir: &Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
    if depth > 8 || out.len() >= 3000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
    items.sort();
    for p in items {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if p.is_dir() {
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            collect_md(&p, depth + 1, out);
        } else {
            let lower = name.to_lowercase();
            if lower.ends_with(".md") || lower.ends_with(".markdown") {
                out.push(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_without_project() {
        assert_eq!(word_summary(12, None, false), "本篇 12 字 · 已保存");
        assert_eq!(word_summary(12, None, true), "本篇 12 字 · ● 未保存");
    }

    #[test]
    fn summary_with_project() {
        assert_eq!(
            word_summary(1200, Some(9800), false),
            "本篇 1200 字 · 项目 9800 字 · 已保存"
        );
        assert_eq!(
            word_summary(1200, Some(9800), true),
            "本篇 1200 字 · 项目 9800 字 · ● 未保存"
        );
    }

    #[test]
    fn clip_hint_keeps_short_and_marks_long() {
        assert_eq!(clip_hint("已保存", 10), "已保存");
        assert_eq!(clip_hint("一二三四五六", 4), "一二三…");
        assert_eq!(clip_hint("abc", 0), "");
    }

    #[test]
    fn location_shows_heading_and_minutes() {
        assert_eq!(location(None, 0), "约 1 分钟");
        assert_eq!(location(Some("第一章"), 900), "第一章 · 约 3 分钟");
    }

    #[test]
    fn project_word_count_skips_hidden_and_non_md() {
        let d = std::env::temp_dir().join(format!("markdocs-status-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::create_dir_all(d.join("notes")).unwrap();
        std::fs::write(d.join("a.md"), "中文四字").unwrap(); // 4
        std::fs::write(d.join("notes/b.md"), "abc def").unwrap(); // 2 个词
        std::fs::write(d.join(".git/c.md"), "不该统计").unwrap();
        std::fs::write(d.join("pic.png"), b"x").unwrap();
        let n = project_word_count(&d);
        assert_eq!(n, 6, "got {n}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
