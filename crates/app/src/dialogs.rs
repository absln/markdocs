//! 应用的模态对话框：宿主是 gpui-kit 的 `Root`（`window.open_dialog`）。
//!
//! 状态真源仍在 `MarkDocs` 上（`pending_close`、`rename_open`、`show_recent`、
//! `lang_menu` 这些字段），每帧由 [`MarkDocs::sync_dialog`] 和 `Root` 的对话框栈对齐：
//! 想要的对话框与当前显示的不一样，就关掉旧的、开新的。这样做的好处是遮罩、居中、焦点圈、
//! Esc、点外面关闭全部由组件库负责，不必在 `render` 里手绘一层 `absolute().inset_0()`
//! 再自己管点击穿透。

use std::path::PathBuf;

use gpui::{Context, Window, div, px, rgb};
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogButtonProps, DialogEntrance};
use gpui_kit::component::input::Input;
use gpui_kit::component::{FocusableExt, Sizable, Size};

use crate::*;

/// 每个对话框都用同一种淡入：在哪儿弹都像原地出现，切换对话框也不会一会儿滑一会儿闪。
pub(crate) const DIALOG_ENTRANCE: DialogEntrance = DialogEntrance::Fade;

/// 当前该显示哪个模态对话框。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DialogKind {
    /// 关窗确认：有未保存改动时的「取消 / 不保存 / 保存并关闭」。
    UnsavedClose,
    /// 改名：输入新文件名，回车或点「重命名」执行。
    Rename,
    /// 最近打开：点一行打开那个文件。
    Recent,
    /// 代码块语言：点一项换语言。
    Lang,
    /// 导出：列出各出口与作用范围，点一行即选路径导出。
    Export,
    /// 历史版本：点一行把那版内容载入编辑器。
    History,
    /// 发布前检查：断链 / 缺图 / 空章节清单，点行跳到出问题的章节。
    BookCheck,
    /// 磁盘 / 内存两栏对照：文件被外部改过时看差异。
    DiskDiff,
    /// 未引用图片回收。
    AssetGc,
    /// 打开另一个文件前的确认：当前文档有未保存改动。
    OpenConfirm,
}

impl MarkDocs {
    /// 每帧把「该显示哪个对话框」对齐到 `Root` 的栈上（见模块注释）。`render` 开头调。
    pub(crate) fn sync_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 输入框里按了回车：这里才有 window，改名在这里落地
        if self.rename_submit {
            self.rename_submit = false;
            if self.rename_open {
                self.do_rename(window, cx);
            }
        }
        // 关窗确认优先级最高：它在的时候别的面板一律不弹（和手绘时代的 `!pending_close` 一致）
        let desired = if self.pending_close {
            Some(DialogKind::UnsavedClose)
        } else if self.open_confirm {
            Some(DialogKind::OpenConfirm)
        } else if self.rename_open {
            Some(DialogKind::Rename)
        } else if self.export_panel_open {
            Some(DialogKind::Export)
        } else if self.history_open {
            Some(DialogKind::History)
        } else if self.book_check_open {
            Some(DialogKind::BookCheck)
        } else if self.asset_gc_open {
            Some(DialogKind::AssetGc)
        } else if self.disk_diff_open {
            Some(DialogKind::DiskDiff)
        } else if self.show_recent {
            Some(DialogKind::Recent)
        } else if self.lang_menu.is_some() {
            Some(DialogKind::Lang)
        } else {
            None
        };
        if desired == self.opened_dialog {
            return;
        }
        self.opened_dialog = desired;
        // 换对话框先收掉旧的，别让两个叠在一起
        window.close_all_dialogs(cx);
        match desired {
            Some(DialogKind::UnsavedClose) => self.open_unsaved_close_dialog(window, cx),
            Some(DialogKind::OpenConfirm) => self.open_open_confirm_dialog(window, cx),
            Some(DialogKind::Rename) => self.open_rename_dialog(window, cx),
            Some(DialogKind::Recent) => self.open_recent_dialog(window, cx),
            Some(DialogKind::Lang) => self.open_lang_dialog(window, cx),
            Some(DialogKind::Export) => self.open_export_dialog(window, cx),
            Some(DialogKind::History) => self.open_history_dialog(window, cx),
            Some(DialogKind::BookCheck) => self.open_book_check_dialog(window, cx),
            Some(DialogKind::AssetGc) => self.open_asset_gc_dialog(window, cx),
            Some(DialogKind::DiskDiff) => self.open_disk_diff_dialog(window, cx),
            None => {}
        }
    }

    /// 关窗确认。三个动作都直接落在 `MarkDocs` 上，按钮高亮/危险色交给 kit 的变体。
    fn open_unsaved_close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            // 每次重建都重新取一遍：脏标签数可能在这期间变了
            let message = app.update(cx, |app, _| app.close_message());
            let for_cancel = app.downgrade();
            let for_discard = app.downgrade();
            let for_save = app.downgrade();
            let for_close = app.downgrade();
            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(i18n::t("close.title").to_string())
                .centered()
                .w(px(420.0))
                .content(move |content, _window, _cx| content.child(message.clone()))
                .footer(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .child(
                            Button::new("md-close-cancel")
                                .label(i18n::t("close.cancel"))
                                .on_click(move |_, window, cx| {
                                    let _ = for_cancel
                                        .update(cx, |app, cx| app.close_cancel(window, cx));
                                }),
                        )
                        .child(
                            Button::new("md-close-discard")
                                .danger()
                                .label(i18n::t("close.discard"))
                                .on_click(move |_, window, cx| {
                                    let _ = for_discard
                                        .update(cx, |app, cx| app.close_discard(window, cx));
                                }),
                        )
                        .child(
                            Button::new("md-close-save")
                                .primary()
                                .label(i18n::t("close.save"))
                                .on_click(move |_, window, cx| {
                                    let _ =
                                        for_save.update(cx, |app, cx| app.close_save(window, cx));
                                }),
                        ),
                )
                // 三个按钮都在 footer 里，默认的 OK / Cancel 一对不要画
                .button_props(DialogButtonProps::default().show_cancel(false))
                // X 按钮、Esc、点遮罩都算「取消」：回到编辑，什么都不改
                .on_close(move |_, window, cx| {
                    let _ = for_close.update(cx, |app, cx| app.close_cancel(window, cx));
                })
        });
    }

    /// 打开文件的确认层：当前文档还有未保存改动，先存 / 直接丢 / 取消。
    fn open_open_confirm_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let message = app.update(cx, |app, _| app.open_confirm_message());
            let for_cancel = app.downgrade();
            let for_discard = app.downgrade();
            let for_save = app.downgrade();
            let for_close = app.downgrade();
            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(i18n::t("openconfirm.title").to_string())
                .centered()
                .w(px(440.0))
                .content(move |content, _window, _cx| content.child(message.clone()))
                .footer(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .child(
                            Button::new("md-open-cancel")
                                .label(i18n::t("close.cancel"))
                                .on_click(move |_, window, cx| {
                                    let _ = for_cancel
                                        .update(cx, |app, cx| app.open_confirm_cancel(window, cx));
                                }),
                        )
                        .child(
                            Button::new("md-open-discard")
                                .danger()
                                .label(i18n::t("openconfirm.discard"))
                                .on_click(move |_, window, cx| {
                                    let _ = for_discard
                                        .update(cx, |app, cx| app.open_confirm_discard(window, cx));
                                }),
                        )
                        .child(
                            Button::new("md-open-save")
                                .primary()
                                .label(i18n::t("openconfirm.save"))
                                .on_click(move |_, window, cx| {
                                    let _ = for_save
                                        .update(cx, |app, cx| app.open_confirm_save(window, cx));
                                }),
                        ),
                )
                .button_props(DialogButtonProps::default().show_cancel(false))
                .on_close(move |_, window, cx| {
                    let _ = for_close.update(cx, |app, cx| app.open_confirm_cancel(window, cx));
                })
        });
    }

    /// 关窗确认上那句说明：文件名 + 一共几个标签是脏的。
    fn close_message(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| i18n::t("doc.untitled").to_string());
        let dirty = self.dirty_tab_count();
        if dirty > 1 {
            i18n::fill_vars(
                i18n::t("close.many"),
                &[("name", &name), ("n", &dirty.to_string())],
            )
        } else {
            i18n::fill_vars(i18n::t("close.one"), &[("name", &name)])
        }
    }

    /// 改名：输入框用 kit 的 `Input`（光标、选区、IME 组合、剪贴板都归组件库管），
    /// 外壳是 kit 的 Dialog，打开时焦点自动落到这个输入框上，所以直接就能打字。
    fn open_rename_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let (input, indexed) = {
                let a = app.read(cx);
                (a.rename_input.clone(), a.palette.ready())
            };
            let hint = if indexed {
                i18n::t("rename.hint.indexed")
            } else {
                i18n::t("rename.hint.plain")
            };
            let for_cancel = app.downgrade();
            let for_ok = app.downgrade();
            let for_close = app.downgrade();
            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(i18n::t("menu.rename").trim_end_matches('…').to_string())
                .centered()
                .w(px(460.0))
                .content(move |content, _window, _cx| {
                    let mut body = content.flex().flex_col().gap_2();
                    if let Some(input) = input.clone() {
                        body = body.child(
                            Input::new(&input)
                                .with_size(Size::Small)
                                .w_full()
                                .focus_ring(true),
                        );
                    }
                    body.child(div().text_xs().text_color(rgb(th().muted)).child(hint))
                })
                .footer(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .child(
                            Button::new("md-rename-cancel")
                                .label(i18n::t("close.cancel"))
                                .on_click(move |_, _window, cx| {
                                    let _ = for_cancel.update(cx, |app, cx| app.rename_cancel(cx));
                                }),
                        )
                        .child(
                            Button::new("md-rename-ok")
                                .primary()
                                .label(i18n::t("rename.ok"))
                                .on_click(move |_, window, cx| {
                                    let _ = for_ok.update(cx, |app, cx| app.do_rename(window, cx));
                                }),
                        ),
                )
                .button_props(DialogButtonProps::default().show_cancel(false))
                .on_close(move |_, _window, cx| {
                    let _ = for_close.update(cx, |app, cx| app.rename_cancel(cx));
                })
        });
    }

    /// 最近打开：一行一个文件，点一行就打开（打开动作自己会收面板）。
    fn open_recent_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let recent: Vec<PathBuf> = app.read(cx).recent.clone();
            let app_for_content = app.clone();
            let for_close = app.downgrade();
            let for_x = app.downgrade();
            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(
                    i18n::t("menu.open_recent")
                        .trim_end_matches('…')
                        .to_string(),
                )
                .centered()
                .w(px(520.0))
                .content(move |content, _window, _cx| {
                    let mut list = div().flex().flex_col().gap_1();
                    if recent.is_empty() {
                        list = list.child(
                            div()
                                .text_sm()
                                .text_color(rgb(th().muted))
                                .child(i18n::t("recent.empty")),
                        );
                    }
                    for (i, p) in recent.iter().take(RECENT_MAX).enumerate() {
                        let target = p.clone();
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| p.display().to_string());
                        let dir = p
                            .parent()
                            .map(|d| d.display().to_string())
                            .unwrap_or_default();
                        let for_open = app_for_content.downgrade();
                        list = list.child(
                            div()
                                .id(gpui::SharedString::from(format!("md-recent-{i}")))
                                .flex()
                                .flex_col()
                                .px_2()
                                .py_1()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(th().code_bg)))
                                .child(div().text_base().text_color(rgb(th().text)).child(name))
                                .child(div().text_xs().text_color(rgb(th().muted)).child(dir))
                                .on_click(move |_, window, cx| {
                                    let _ = for_open.update(cx, |app, cx| {
                                        app.open_path(&target, window, cx);
                                    });
                                }),
                        );
                    }
                    content.child(list)
                })
                .footer(
                    div().flex().flex_row().justify_end().w_full().child(
                        Button::new("md-recent-close")
                            .label(i18n::t("common.close"))
                            .on_click(move |_, _window, cx| {
                                let _ = for_close.update(cx, |app, cx| app.close_recent(cx));
                            }),
                    ),
                )
                .button_props(DialogButtonProps::default().show_cancel(false))
                .on_close(move |_, _window, cx| {
                    let _ = for_x.update(cx, |app, cx| app.close_recent(cx));
                })
        });
    }

    /// 历史版本：一行一份快照，点一行载入编辑器（写不写回磁盘交给 Ctrl+S）。
    fn open_history_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let rows: Vec<(String, PathBuf)> = app.read(cx).history_rows.clone();
            let app_for_content = app.clone();
            let for_close = app.downgrade();
            let for_x = app.downgrade();
            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(i18n::t("menu.history").trim_end_matches('…').to_string())
                .centered()
                .w(px(460.0))
                .content(move |content, _window, _cx| {
                    let mut list = div().flex().flex_col().gap_1();
                    if rows.is_empty() {
                        list = list.child(
                            div()
                                .text_sm()
                                .text_color(rgb(th().muted))
                                .child(i18n::t("history.empty")),
                        );
                    }
                    for (i, (label, snap)) in rows.iter().enumerate() {
                        let target = snap.clone();
                        let for_pick = app_for_content.downgrade();
                        let for_diff = app_for_content.downgrade();
                        let diff_target = snap.clone();
                        let diff_label = label.clone();
                        list = list.child(
                            div()
                                .id(gpui::SharedString::from(format!("md-hist-{i}")))
                                .px_2()
                                .py_1()
                                .rounded(px(6.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(th().code_bg)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .text_base()
                                        .text_color(rgb(th().text))
                                        .child(label.clone()),
                                )
                                .child(
                                    Button::new(gpui::SharedString::from(format!(
                                        "md-hist-diff-{i}"
                                    )))
                                    .label(i18n::t("diff.compare"))
                                    .on_click(
                                        move |_, window, cx| {
                                            let _ = for_diff.update(cx, |app, cx| {
                                                app.open_snapshot_diff(
                                                    &diff_label,
                                                    &diff_target,
                                                    window,
                                                    cx,
                                                );
                                            });
                                        },
                                    ),
                                )
                                .on_click(move |_, window, cx| {
                                    let _ = for_pick.update(cx, |app, cx| {
                                        app.load_history(&target, window, cx);
                                    });
                                }),
                        );
                    }
                    content.child(list).child(
                        div()
                            .pt_2()
                            .text_xs()
                            .text_color(rgb(th().muted))
                            .child(i18n::t("history.hint")),
                    )
                })
                .footer(
                    div().flex().flex_row().justify_end().w_full().child(
                        Button::new("md-hist-close")
                            .label(i18n::t("common.close"))
                            .on_click(move |_, _window, cx| {
                                let _ = for_close.update(cx, |app, cx| app.close_history(cx));
                            }),
                    ),
                )
                .button_props(DialogButtonProps::default().show_cancel(false))
                .on_close(move |_, _window, cx| {
                    let _ = for_x.update(cx, |app, cx| app.close_history(cx));
                })
        });
    }

    /// 代码块语言：两列网格，点一项换掉这个围栏的语言并收起。
    fn open_lang_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let (idx, cur) = {
                let a = app.read(cx);
                let Some(idx) = a.lang_menu else {
                    return dialog;
                };
                let cur = a
                    .editor
                    .doc
                    .blocks
                    .get(idx)
                    .and_then(|b| b.fence_info.clone())
                    .unwrap_or_default();
                (idx, cur)
            };
            let app_for_content = app.clone();
            let for_close = app.downgrade();
            let for_x = app.downgrade();
            dialog
                .entrance(DIALOG_ENTRANCE)
                .title(i18n::t("lang.title").to_string())
                .centered()
                .w(px(340.0))
                .content(move |content, _window, _cx| {
                    // 两列排：17 个语言竖着排会把面板顶出屏幕
                    let mut grid = div().flex().flex_row().gap_1();
                    let mut col = div().flex().flex_col().gap_1().w(px(150.0));
                    for (i, (label, name)) in LANGUAGES.iter().enumerate() {
                        let name_owned = name.to_string();
                        let picked = cur.eq_ignore_ascii_case(name);
                        let for_pick = app_for_content.downgrade();
                        let item = div()
                            .id(gpui::SharedString::from(format!("md-lang-{i}")))
                            .px_2()
                            .py_1()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .text_sm()
                            .text_color(if picked {
                                rgb(th().accent)
                            } else {
                                rgb(th().text)
                            })
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(*label)
                            .on_click(move |_, _window, cx| {
                                let _ = for_pick.update(cx, |app, cx| {
                                    app.set_lang(idx, Some(&name_owned), cx);
                                });
                            });
                        col = col.child(item);
                        if i == LANGUAGES.len() / 2 {
                            grid = grid.child(col);
                            col = div().flex().flex_col().gap_1().w(px(150.0));
                        }
                    }
                    grid = grid.child(col);
                    content.child(grid)
                })
                .footer(
                    div().flex().flex_row().justify_end().w_full().child(
                        Button::new("md-lang-close")
                            .label(i18n::t("common.close"))
                            .on_click(move |_, _window, cx| {
                                let _ = for_close.update(cx, |app, cx| app.close_lang(cx));
                            }),
                    ),
                )
                .button_props(DialogButtonProps::default().show_cancel(false))
                .on_close(move |_, _window, cx| {
                    let _ = for_x.update(cx, |app, cx| app.close_lang(cx));
                })
        });
    }

    /// 导出：一行一个出口，作用范围写在行里（单篇 / 整书），点一行就是选它。
    fn open_export_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let scope = {
                let a = app.read(cx);
                if a.project_root.is_some() {
                    i18n::fill_vars(
                        "项目《{name}》：单篇与整书都能导；导出物不改写源 .md",
                        &[("name", &a.project_title)],
                    )
                } else {
                    "当前文件不在项目里，只能导出当前文档；导出物不改写源 .md".to_string()
                }
            };
            let app_for_content = app.clone();
            let for_close = app.downgrade();
            dialog
                .entrance(DIALOG_ENTRANCE)
                .title("导出")
                .centered()
                .w(px(560.0))
                .content(move |content, _window, _cx| {
                    let rows: [(ExportJob, &str, &str); 6] = [
                        (
                            ExportJob::doc(ExportKind::Html),
                            "HTML（当前文档）",
                            "单篇、图片内嵌，可直接打开或打印",
                        ),
                        (
                            ExportJob::doc(ExportKind::Docx),
                            "Word（当前文档）",
                            "标题 / 段落 / 列表 / 表格 / 图片 / 链接",
                        ),
                        (
                            ExportJob::doc(ExportKind::Pdf),
                            "PDF（当前文档）",
                            "A4 分页，借系统里的 Edge / Chrome 直接转成 PDF",
                        ),
                        (
                            ExportJob::book(ExportKind::Html),
                            "HTML（整个项目）",
                            "所有章节合成一个单文件，需要项目（.git 仓库或含 project.md 的目录）",
                        ),
                        (
                            ExportJob::book(ExportKind::Epub),
                            "EPUB 电子书（整个项目）",
                            "章节顺序、图片打包、包内互链",
                        ),
                        (
                            ExportJob::book(ExportKind::Site),
                            "静态网站（整个项目）",
                            "index.html + chapters/ + assets/",
                        ),
                    ];
                    let mut body = content.flex().flex_col().gap_1().child(
                        div()
                            .pb_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child(scope.clone()),
                    );
                    for (job, title, desc) in rows {
                        let for_pick = app_for_content.downgrade();
                        body = body.child(
                            div()
                                .id(gpui::SharedString::from(format!("md-export-{title}")))
                                .px_2()
                                .py_1()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .flex()
                                .flex_col()
                                .hover(|s| s.bg(rgb(th().code_bg)))
                                .child(div().text_sm().text_color(rgb(th().text)).child(title))
                                .child(div().text_xs().text_color(rgb(th().muted)).child(desc))
                                .on_click(move |_, window, cx| {
                                    let _ = for_pick.update(cx, |app, cx| {
                                        app.export_panel_open = false;
                                        app.export_target(job, window, cx);
                                    });
                                }),
                        );
                    }
                    body
                })
                .button_props(DialogButtonProps::default().show_cancel(false))
                .on_close(move |_, _window, cx| {
                    let _ = for_close.update(cx, |app, cx| app.close_export(cx));
                })
        });
    }
}
