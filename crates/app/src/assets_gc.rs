//! 未引用图片回收面板：列出项目里没人引用的图片，一键移到 `.trash/`（可撤销）。
//!
//! 以前打开过的旧批也能撤销：账本在 `<项目>/.trash/index.tsv`，跨会话一直在。

use gpui::{Context, Window, div, px, rgb};
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogButtonProps;

use crate::dialogs::DIALOG_ENTRANCE;
use crate::*;

/// 列表里最多列这么多条，再多只提示数量
const MAX_LIST: usize = 100;

impl MarkDocs {
    pub(crate) fn open_asset_gc_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let (root, list) = {
                let a = app.read(cx);
                match a.project_root.clone() {
                    Some(r) => (Some(r.clone()), markdocs_core::assets::unused_images(&r)),
                    None => (None, Vec::new()),
                }
            };
            let for_close = app.downgrade();
            let for_onclose = app.downgrade();
            let for_clean = app.downgrade();
            let for_undo = app.downgrade();
            let clean_list = list.clone();
            let clean_root = root.clone();

            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(i18n::t("menu.asset_gc").to_string())
                .centered()
                .w(px(560.0))
                .content(move |content, _window, _cx| {
                    let mut out = content.flex().flex_col().gap_1();
                    match &root {
                        None => {
                            out = out.child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child(i18n::t("asset.noproject").to_string()),
                            );
                        }
                        Some(r) => {
                            out = out.child(div().text_xs().text_color(rgb(th().muted)).child(
                                format!("{} · {}", r.display(), i18n::t("asset.trash_note")),
                            ));
                            if list.is_empty() {
                                out = out.child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(th().text))
                                        .child(i18n::t("asset.none").to_string()),
                                );
                            } else {
                                let mut col = div().flex().flex_col().w_full();
                                for f in list.iter().take(MAX_LIST) {
                                    let rel = f.strip_prefix(r).unwrap_or(f);
                                    col = col.child(
                                        div()
                                            .w_full()
                                            .truncate()
                                            .text_xs()
                                            .text_color(rgb(th().muted))
                                            .child(rel.to_string_lossy().replace('\\', "/")),
                                    );
                                }
                                out = out.child(col);
                                if list.len() > MAX_LIST {
                                    out = out.child(
                                        div().text_xs().text_color(rgb(th().muted)).child(format!(
                                            "共 {} 张，只列出前 {MAX_LIST} 张",
                                            list.len()
                                        )),
                                    );
                                }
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
                            Button::new("md-gc-undo")
                                .label(i18n::t("asset.undo"))
                                .on_click(move |_, _window, cx| {
                                    let _ = for_undo.update(cx, |app, cx| {
                                        let Some(root) = app.project_root.clone() else {
                                            return;
                                        };
                                        let n = markdocs_core::assets::undo_last(&root);
                                        app.asset_gc_open = false;
                                        app.status = Some(if n == 0 {
                                            i18n::t("asset.undone_none").to_string()
                                        } else {
                                            format!("已恢复 {n} 张图片")
                                        });
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            Button::new("md-gc-clean")
                                .label(i18n::t("asset.clean"))
                                .on_click(move |_, _window, cx| {
                                    let _ = for_clean.update(cx, |app, cx| {
                                        let (Some(root), true) =
                                            (clean_root.clone(), !clean_list.is_empty())
                                        else {
                                            app.status = Some(i18n::t("asset.none").to_string());
                                            cx.notify();
                                            return;
                                        };
                                        let n = markdocs_core::assets::move_to_trash(
                                            &root,
                                            &clean_list,
                                        );
                                        app.asset_gc_open = false;
                                        app.status = Some(format!(
                                            "已移入 {} 张到 {}",
                                            n,
                                            root.join(".trash").display()
                                        ));
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            Button::new("md-gc-close")
                                .label(i18n::t("common.close"))
                                .on_click(move |_, _window, cx| {
                                    let _ = for_close.update(cx, |app, cx| app.close_asset_gc(cx));
                                }),
                        ),
                )
                .button_props(DialogButtonProps::default().show_cancel(false))
                .on_close(move |_, _window, cx| {
                    let _ = for_onclose.update(cx, |app, cx| app.close_asset_gc(cx));
                })
        });
    }

    fn close_asset_gc(&mut self, cx: &mut Context<Self>) {
        self.asset_gc_open = false;
        cx.notify();
    }
}
