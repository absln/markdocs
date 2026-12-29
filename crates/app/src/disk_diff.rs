//! 磁盘 / 内存两栏对照面板。用来在「文件被外部改过」时看清差异，
//! 不做自动合并：覆盖还是留内存，仍然由 Ctrl+S 与「重新载入」决定。

use gpui::{Context, Window, div, px, rgb};
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogButtonProps;

use crate::dialogs::DIALOG_ENTRANCE;
use crate::*;

/// 面板里最多画这么多行，再长就只看前一段（冲突通常只在局部）
const MAX_ROWS: usize = 300;

impl MarkDocs {
    pub(crate) fn open_disk_diff_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            // (文件名, 两栏内容或读盘失败原因)
            let state: Option<(
                String,
                Result<(Vec<markdocs_core::diff::Row>, Vec<markdocs_core::diff::Row>), String>,
            )> = {
                let a = app.read(cx);
                match a.path.clone() {
                    Some(p) => {
                        let val = match a.disk_text_now() {
                            Ok(d) => Ok(markdocs_core::diff::side_by_side(
                                &d,
                                &a.editor.document_text(),
                            )),
                            Err(e) => Err(e),
                        };
                        Some((p.display().to_string(), val))
                    }
                    None => None,
                }
            };
            let for_close = app.downgrade();
            let for_onclose = app.downgrade();
            let for_reload = app.downgrade();

            let body_col: String;
            let pairs = match state {
                Some((name, Ok((l, r)))) => {
                    body_col = name;
                    let diff_count = l
                        .iter()
                        .filter(|x| x.kind != markdocs_core::diff::RowKind::Same)
                        .count();
                    Some((l, r, diff_count))
                }
                Some((name, Err(e))) => {
                    body_col = format!("{name}：读不出来（{e}）");
                    None
                }
                None => {
                    body_col = i18n::t("diff.nofile").to_string();
                    None
                }
            };

            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(i18n::t("menu.disk_diff").to_string())
                .centered()
                .w(px(720.0))
                .content(move |content, _window, _cx| {
                    let mut out = content.flex().flex_col().gap_1();
                    match &pairs {
                        None => {
                            out = out.child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child(body_col.clone()),
                            );
                        }
                        Some((left, right, n)) => {
                            out = out.child(div().text_xs().text_color(rgb(th().muted)).child(
                                format!(
                                    "{body_col} · 磁盘 {} 行 / 内存 {} 行 · {} 处不同",
                                    left.len(),
                                    right.len(),
                                    n
                                ),
                            ));
                            let truncated = left.len() > MAX_ROWS;
                            let upto = left.len().min(MAX_ROWS);
                            let mut grid = div().flex().flex_row().gap_2().w_full();
                            for side in [0usize, 1] {
                                let mut col = div().flex().flex_col().flex_1().min_w(px(0.0));
                                for i in 0..upto {
                                    let row = if side == 0 { &left[i] } else { &right[i] };
                                    let bg = match row.kind {
                                        markdocs_core::diff::RowKind::Same => None,
                                        _ => Some(rgb(th().code_bg)),
                                    };
                                    let text = match row.no {
                                        Some(no) => format!("{no:>4}  {}", row.text),
                                        None => String::from("     ·"),
                                    };
                                    let mut line = div()
                                        .w_full()
                                        .text_xs()
                                        .text_color(
                                            if row.kind == markdocs_core::diff::RowKind::Same {
                                                rgb(th().muted)
                                            } else {
                                                rgb(th().text)
                                            },
                                        )
                                        .child(text);
                                    if let Some(c) = bg {
                                        line = line.bg(c);
                                    }
                                    col = col.child(line);
                                }
                                grid = grid.child(col);
                            }
                            out = out.child(grid);
                            if truncated {
                                out = out.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(format!("只显示前 {MAX_ROWS} 行")),
                                );
                            }
                        }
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
                        .child(
                            Button::new("md-diff-reload")
                                .label(i18n::t("diff.reload"))
                                .on_click(move |_, window, cx| {
                                    let _ = for_reload.update(cx, |app, cx| {
                                        app.reload_from_disk(window, cx);
                                    });
                                }),
                        )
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
                    let _ = for_onclose.update(cx, |app, cx| app.close_disk_diff(cx));
                })
        });
    }

    fn disk_text_now(&self) -> Result<String, String> {
        let p = self
            .path
            .as_ref()
            .ok_or_else(|| String::from("没有打开文件"))?;
        std::fs::read_to_string(p).map_err(|e| e.to_string())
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
