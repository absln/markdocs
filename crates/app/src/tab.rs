//! 标签页的数据结构与纯逻辑：`Doc`（一个标签背后的完整文档状态）、
//! 标签名、按项目恢复现场的筛选。
//!
//! 渲染仍在 `main.rs`（需要 `MarkDocs` 的点击/拖拽回调）；这里放可单测的部分。

use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{Context, Render, Window, div, rgb};

use markdocs_core::editor::Editor;

use crate::theme::th;

/// 一个标签页背后的完整文档状态。
///
/// 多标签不需要把 `MarkDocs` 拆成一堆 `Entity`，只需要「把非活动文档整体搬走、
/// 把目标整体搬回来」——`Editor` 里本来就装着光标、滚动位置、撤销栈，
/// 开关标签页天然保持原样。搬运用 move 而不是 clone，标签里的文档再大也没有拷贝开销。
pub(crate) struct Doc {
    pub(crate) editor: Editor,
    pub(crate) path: Option<PathBuf>,
    pub(crate) saved_rev: u64,
    pub(crate) base_dir: Option<PathBuf>,
    /// 上次写进这个文件的全文。区间写要靠它算「哪一段变了」，
    /// 和盘上内容不一致时（外部改过）就必须整份写
    pub(crate) disk_text: Option<String>,
}

impl Doc {
    pub(crate) fn is_dirty(&self) -> bool {
        self.editor.revision != self.saved_rev
    }

    /// 标签栏上显示的名字
    pub(crate) fn name(&self) -> String {
        tab_label(self.path.as_deref())
    }
}

/// 标签显示名：文件名，没有路径就是「未命名」
pub(crate) fn tab_label(path: Option<&Path>) -> String {
    path.and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "未命名".to_string())
}

/// 去掉 Windows canonicalize 的 `\\?\` 前缀，便于比较两个路径
pub(crate) fn normalize_path(p: &Path) -> PathBuf {
    let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    match abs.to_string_lossy().strip_prefix(r"\\?\") {
        Some(plain) => PathBuf::from(plain),
        None => abs,
    }
}

/// 按项目恢复现场：从项目会话里挑出还要补开的文件。
///
/// 当前正要打开的那份（`already_open`）不重复开；已经不存在的文件跳过。
pub(crate) fn project_restore_plan(
    session: &[PathBuf],
    already_open: Option<&Path>,
) -> Vec<PathBuf> {
    let current = already_open.map(normalize_path);
    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    if let Some(c) = &current {
        seen.push(c.clone());
    }
    for p in session {
        if !p.is_file() {
            continue;
        }
        let np = normalize_path(p);
        if seen.iter().any(|q| q == &np) {
            continue;
        }
        seen.push(np);
        out.push(p.clone());
    }
    out
}

/// 拖拽标签时带的值：源下标 + 名字（预览要用）
#[derive(Clone)]
pub(crate) struct TabDrag {
    pub(crate) from: usize,
    pub(crate) name: String,
}

/// 拖拽标签时的插入位置指示线：一条和标签等高的竖条
pub(crate) fn drop_marker(i: usize) -> impl IntoElement {
    div()
        .id(("md-tab-drop", i))
        .flex_none()
        .w(gpui::px(3.0))
        .h(gpui::px(16.0))
        .rounded_sm()
        .bg(rgb(th().accent))
}

/// 拖拽时跟着鼠标的那块小预览
pub(crate) struct TabGhost {
    pub(crate) name: String,
}

impl Render for TabGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .bg(rgb(th().page))
            .border_1()
            .border_color(rgb(th().accent))
            .text_sm()
            .text_color(rgb(th().text))
            .child(self.name.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("markdocs-tab-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn label_falls_back_to_untitled() {
        assert_eq!(tab_label(None), "未命名");
        assert_eq!(
            tab_label(Some(Path::new("D:/book/01-序章.md"))),
            "01-序章.md"
        );
    }

    #[test]
    fn restore_plan_skips_current_missing_and_duplicates() {
        let d = tmpdir("plan");
        let a = d.join("a.md");
        let b = d.join("b.md");
        let missing = d.join("gone.md");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let session = vec![a.clone(), b.clone(), missing, a.clone()];
        let plan = project_restore_plan(&session, Some(&a));
        assert_eq!(plan, vec![b.clone()], "只补开没开的已有文件，不重复");
        // 没有当前文件时全都恢复，去重
        let plan = project_restore_plan(&session, None);
        assert_eq!(plan, vec![a.clone(), b.clone()]);
        // 相对路径写的当前文件也能匹配到会话里的绝对路径
        let plan = project_restore_plan(&session, Some(&a));
        assert_eq!(plan.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
