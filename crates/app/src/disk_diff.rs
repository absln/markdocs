//! 两栏只读对照面板。两种用法共用一套渲染：
//! - 磁盘 / 内存：文件被外部改过时看清差异，载入另一份由用户决定；
//! - 历史版本 / 当前：给「翻历史」一个能看清改了哪几行的入口。
//! 都不做自动合并。

use std::path::Path;

use gpui::{Context, Window, div, px, rgb};
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogButtonProps;
use markdocs_core::diff::{Row, RowKind, side_by_side};

use crate::dialogs::DIALOG_ENTRANCE;
use crate::*;

/// 面板里最多画这么多行，再长就只看前一段（冲突通常只在局部）
const MAX_ROWS: usize = 300;

/// 一次对照要显示什么
pub(crate) struct DiffView {
    pub title: String,
    pub left_tag: String,
    pub right_tag: String,
    pub left: Vec<Row>,
    pub right: Vec<Row>,
    /// 面板副标题里的文件名或说明
    pub name: String,
    /// 是否给「按磁盘重新载入」入口（历史对照不给）
    pub reload: bool,
}

impl MarkDocs {
    /// 历史版本对照：快照 vs 编辑器里的当前内容
    pub(crate) fn open_snapshot_diff(
        &mut self,
        label: &str,
        snap: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(old) = history::load(snap) else {
            self.status = Some(i18n::t("history.empty").to_string());
            cx.notify();
            return;
        };
        let now = self.editor.document_text();
        let (left, right) = side_by_side(&old, &now);
        self.diff_view = Some(DiffView {
            title: format!(
                "{} · {label}",
                i18n::t("menu.history").trim_end_matches('…')
            ),
            left_tag: i18n::t("diff.snapshot").to_string(),
            right_tag: i18n::t("diff.current").to_string(),
            left,
            right,
            name: self.file_label(),
            reload: false,
        });
        self.history_open = false;
        self.disk_diff_open = true;
        let _ = window;
        cx.notify();
    }

    /// 磁盘 / 内存对照：菜单点进来的那条路
    pub(crate) fn open_disk_diff_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.diff_view.is_none() {
            let Some(p) = self.path.clone() else {
                self.diff_view = Some(DiffView {
                    title: i18n::t("menu.disk_diff").to_string(),
                    left_tag: i18n::t("diff.disk").to_string(),
                    right_tag: i18n::t("diff.memory").to_string(),
                    left: Vec::new(),
                    right: Vec::new(),
                    name: i18n::t("diff.nofile").to_string(),
                    reload: false,
                });
                return self.render_diff_dialog(window, cx);
            };
            let (left, right) = match std::fs::read_to_string(&p) {
                Ok(d) => side_by_side(&d, &self.editor.document_text()),
                // 读不出来时给空对照，正文区只留说明
                Err(_) => (Vec::new(), Vec::new()),
            };
            self.diff_view = Some(DiffView {
                title: i18n::t("menu.disk_diff").to_string(),
                left_tag: i18n::t("diff.disk").to_string(),
                right_tag: i18n::t("diff.memory").to_string(),
                left,
                right,
                name: p.display().to_string(),
                reload: true,
            });
        }
        self.render_diff_dialog(window, cx);
    }

    fn file_label(&self) -> String {
        match self.path.as_ref() {
            Some(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string()),
            None => i18n::t("diff.nofile").to_string(),
        }
    }

    fn render_diff_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.diff_view.take() else {
            return;
        };
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, _cx| {
            let for_close = app.downgrade();
            let for_x = app.downgrade();
            let for_reload = app.downgrade();
            let (left_tag, right_tag, left, right, name, reload) = (
                view.left_tag.clone(),
                view.right_tag.clone(),
                view.left.clone(),
                view.right.clone(),
                view.name.clone(),
                view.reload,
            );
            let diff_count = left.iter().filter(|x| x.kind != RowKind::Same).count();
            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(view.title.clone())
                .centered()
                .w(px(720.0))
                .content(move |content, _window, _cx| {
                    if left.is_empty() && right.is_empty() {
                        return content.child(
                            div()
                                .text_sm()
                                .text_color(rgb(th().muted))
                                .child(name.clone()),
                        );
                    }
                    let upto = left.len().min(MAX_ROWS);
                    let mut grid = div().flex().flex_row().gap_2().w_full();
                    for side in [0usize, 1] {
                        let mut col = div().flex().flex_col().flex_1().min_w(px(0.0));
                        for i in 0..upto {
                            let row = if side == 0 { &left[i] } else { &right[i] };
                            let text = match row.no {
                                Some(no) => format!("{no:>4}  {}", row.text),
                                None => String::from("     ·"),
                            };
                            let mut line = div()
                                .w_full()
                                .text_xs()
                                .text_color(if row.kind == RowKind::Same {
                                    rgb(th().muted)
                                } else {
                                    rgb(th().text)
                                })
                                .child(text);
                            if row.kind != RowKind::Same {
                                line = line.bg(rgb(th().code_bg));
                            }
                            col = col.child(line);
                        }
                        grid = grid.child(col);
                    }
                    let mut out = content
                        .child(div().text_xs().text_color(rgb(th().muted)).child(format!(
                            "{name} · {left_tag} {} 行 / {right_tag} {} 行 · {diff_count} 处不同",
                            left.len(),
                            right.len()
                        )))
                        .child(grid);
                    if left.len() > MAX_ROWS {
                        out = out.child(
                            div()
                                .text_xs()
                                .text_color(rgb(th().muted))
                                .child(format!("只显示前 {MAX_ROWS} 行")),
                        );
                    }
                    out
                })
                .footer(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .w_full()
                        .when(reload, |d| {
                            d.child(
                                Button::new("md-diff-reload")
                                    .label(i18n::t("diff.reload"))
                                    .on_click(move |_, window, cx| {
                                        let _ = for_reload.update(cx, |app, cx| {
                                            app.reload_from_disk(window, cx);
                                        });
                                    }),
                            )
                        })
                        .child(
                            Button::new("md-diff-close")
                                .label(i18n::t("common.close"))
                                .on_click(move |_, _window, cx| {
                                    let _ = for_close.update(cx, |app, cx| app.close_disk_diff(cx));
                                }),
                        ),
                )
                .button_props(DialogButtonProps::default().show_cancel(false))
                .on_close(move |_, _window, cx| {
                    let _ = for_x.update(cx, |app, cx| app.close_disk_diff(cx));
                })
        });
    }

    fn close_disk_diff(&mut self, cx: &mut Context<Self>) {
        self.disk_diff_open = false;
        cx.notify();
    }

    /// 以磁盘为准重载当前文件：内存改动先落一份历史快照（「历史版本」里还能取回）。
    fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.path.clone() else {
            return;
        };
        let mem = self.editor.document_text();
        history::snapshot(&p, &mem);
        self.disk_diff_open = false;
        self.open_path(&p, window, cx);
        self.status = Some(format!(
            "已按磁盘内容重新载入 → {}（原改动存进历史版本）",
            p.display()
        ));
        cx.notify();
    }
}
