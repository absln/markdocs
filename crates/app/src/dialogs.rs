//! 应用的模态对话框：宿主是 gpui-kit 的 `Root`（`window.open_dialog`）。
//!
//! 状态真源仍在 `MarkDocs` 上（`pending_close` 这类字段），每帧由
//! [`MarkDocs::sync_dialog`] 和 `Root` 的对话框栈对齐：想要的对话框与当前显示的不一样，
//! 就关掉旧的、开新的。这样做的好处是遮罩、居中、焦点圈、Esc、点外面关闭全部由组件库
//! 负责，不必在 `render` 里手绘一层 `absolute().inset_0()` 再自己管点击穿透。

use gpui::{Context, Window, div, px};
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogButtonProps, DialogEntrance};

use crate::*;

/// 每个对话框都用同一种淡入：在哪儿弹都像原地出现，切换对话框也不会一会儿滑一会儿闪。
pub(crate) const DIALOG_ENTRANCE: DialogEntrance = DialogEntrance::Fade;

/// 当前该显示哪个模态对话框。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DialogKind {
    /// 关窗确认：有未保存改动时的「取消 / 不保存 / 保存并关闭」。
    UnsavedClose,
}

impl MarkDocs {
    /// 每帧把「该显示哪个对话框」对齐到 `Root` 的栈上（见模块注释）。`render` 开头调。
    pub(crate) fn sync_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let desired = if self.pending_close {
            Some(DialogKind::UnsavedClose)
        } else {
            None
        };
        if desired == self.opened_dialog {
            return;
        }
        self.opened_dialog = desired;
        // 换对话框先收掉旧的，别让两个叠在一起
        window.close_all_dialogs(cx);
        if desired == Some(DialogKind::UnsavedClose) {
            self.open_unsaved_close_dialog(window, cx);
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
}
