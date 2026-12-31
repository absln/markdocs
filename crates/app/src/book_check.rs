//! 发布前检查面板：把 `export::check` 的清单摆出来，点一行跳到出问题的章节。

use std::path::PathBuf;

use gpui::{Context, Window, div, px, rgb};
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogButtonProps;

use crate::dialogs::DIALOG_ENTRANCE;
use crate::*;

impl MarkDocs {
    /// 成书出版：断链、缺图、空章节、重名歧义一次列全，点行打开对应章节。
    pub(crate) fn open_book_check_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let rows: Vec<(String, Option<PathBuf>)> = {
                let a = app.read(cx);
                match a.project_root.clone() {
                    Some(root) => match book_export::book_from_project(&root) {
                        Ok((book, notes)) => {
                            let mut out: Vec<(String, Option<PathBuf>)> = Vec::new();
                            for n in &notes {
                                out.push((format!("组装提醒：{n}"), None));
                            }
                            let issues = markdocs_core::export::check::check_book(&book);
                            for i in &issues {
                                let file = i
                                    .chapter
                                    .and_then(|ci| book.chapters.get(ci))
                                    .map(|ch| root.join(&ch.source_path));
                                out.push((i.message(), file));
                            }
                            // 断链缺图之外，再把 EPUB 出包结构的自检结果摆在同一张清单里
                            if !issues.iter().any(|i| {
                                i.kind == markdocs_core::export::check::IssueKind::EmptyBook
                            }) {
                                for i in markdocs_core::export::epub_check::epub_selfcheck(&book) {
                                    out.push((i.message(), None));
                                }
                            }
                            if out.is_empty() {
                                out.push((i18n::t("book.ok").to_string(), None));
                            }
                            out
                        }
                        Err(e) => vec![(format!("无法读取整书：{e}"), None)],
                    },
                    None => vec![(i18n::t("book.noproject").to_string(), None)],
                }
            };
            let app_for_content = app.clone();
            let for_close = app.downgrade();
            let for_onclose = app.downgrade();
            let for_x = app.downgrade();
            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(i18n::t("menu.book_check").to_string())
                .centered()
                .w(px(520.0))
                .content(move |content, _window, _cx| {
                    let mut list = div().flex().flex_col().gap_1();
                    for (i, (msg, target)) in rows.iter().enumerate() {
                        let jump = target.clone();
                        let for_pick = app_for_content.downgrade();
                        let mut row = div()
                            .id(gpui::SharedString::from(format!("md-book-{i}")))
                            .px_2()
                            .py_1()
                            .rounded(px(6.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .text_color(rgb(th().text));
                        if jump.is_some() {
                            row = row
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(th().code_bg)))
                                .on_click(move |_, window, cx| {
                                    if let Some(p) = jump.clone() {
                                        let _ = for_pick.update(cx, |app, cx| {
                                            app.open_path(&p, window, cx);
                                        });
                                    }
                                });
                        }
                        list = list.child(row.child(div().child(msg.clone())));
                    }
                    content.child(list)
                })
                .footer(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .w_full()
                        .child(
                            Button::new("md-book-recheck")
                                .label(i18n::t("book.recheck"))
                                .on_click(move |_, window, cx| {
                                    let _ = for_x.update(cx, |app, cx| {
                                        window.close_all_dialogs(cx);
                                        app.open_book_check_dialog(window, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("md-book-close")
                                .label(i18n::t("common.close"))
                                .on_click(move |_, _window, cx| {
                                    let _ =
                                        for_close.update(cx, |app, cx| app.close_book_check(cx));
                                }),
                        ),
                )
                .button_props(DialogButtonProps::default().show_cancel(false))
                .on_close(move |_, _window, cx| {
                    let _ = for_onclose.update(cx, |app, cx| app.close_book_check(cx));
                })
        });
    }

    fn close_book_check(&mut self, cx: &mut Context<Self>) {
        self.book_check_open = false;
        cx.notify();
    }
}
