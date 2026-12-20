//! 系统设置对话框（对齐 DbGlass 的形状）：点标题栏的 `⚙` 弹出一个居中的框，
//! 左边是分类，右边是那一页的内容，底部只有「关闭」——
//! 每一项都是「改完立刻生效」，没有「应用 / 取消」两套状态。
//!
//! 为什么从「标题栏下的小浮层」改成对话框：
//! 1. 条目已经涨到十来个（字号、行距、主题、主题文件、语言、语法标记、更新源、自动检查、
//!    快捷键、关于），浮层再往下长会把正文挤掉；
//! 2. 主题、语言、更新源这类东西是「偶尔进来改一次」，放在常驻浮层里反而挡视线；
//! 3. 快捷键和关于本来没地方放，现在归位。

use gpui::{AnyElement, Context, Window, div, px, relative, rgb, rgba};

use crate::theme::{fs, line_ratio, markup_always, th};
use crate::update;
use crate::*;

/// 设置窗左侧的分类。四项，顺序固定：
/// 通用 → 快捷键 → 集成到操作系统 → 关于（「关于」里放检查更新，更新源支持 CNB / Gitee / GitHub）。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Shortcuts,
    Integration,
    About,
}

impl SettingsTab {
    const ALL: [SettingsTab; 4] = [
        SettingsTab::General,
        SettingsTab::Shortcuts,
        SettingsTab::Integration,
        SettingsTab::About,
    ];

    fn title(self) -> &'static str {
        match self {
            SettingsTab::General => i18n::t("cfg.general"),
            SettingsTab::Shortcuts => i18n::t("cfg.shortcuts"),
            SettingsTab::Integration => i18n::t("cfg.integration"),
            SettingsTab::About => i18n::t("cfg.about"),
        }
    }

    fn id(self) -> &'static str {
        match self {
            SettingsTab::General => "md-cfg-nav-general",
            SettingsTab::Shortcuts => "md-cfg-nav-shortcuts",
            SettingsTab::Integration => "md-cfg-nav-integration",
            SettingsTab::About => "md-cfg-nav-about",
        }
    }
}

/// 快捷键表：`(分组, 键, 说明键)`。只列真正绑了的（`main.rs` 的 `cx.bind_keys` 是唯一真相，
/// 这里抄错就会在界面上骗人——有测试盯着 `Ctrl+` 和「说明键存在」两条）。
const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "cfg.sc.file",
        &[
            ("Ctrl+N", "menu.new_tab"),
            ("Ctrl+O", "menu.open"),
            ("Ctrl+S", "menu.save"),
            ("Ctrl+Shift+S", "menu.save_as"),
            ("Ctrl+W", "menu.close_tab"),
            ("Ctrl+Tab", "cfg.sc.next_tab"),
        ],
    ),
    (
        "cfg.sc.edit",
        &[
            ("Ctrl+Z", "menu.undo"),
            ("Ctrl+Shift+Z", "menu.redo"),
            ("Ctrl+F", "menu.find"),
            ("Ctrl+H", "menu.replace"),
            ("Ctrl+A", "menu.select_all"),
            ("Ctrl+B", "menu.bold"),
            ("Ctrl+P", "cfg.sc.palette"),
        ],
    ),
    (
        "cfg.sc.view",
        &[
            ("Ctrl+/", "menu.source"),
            ("Ctrl+Shift+O", "menu.outline"),
            ("Ctrl+Shift+N", "menu.nav"),
            ("Ctrl+Shift+B", "menu.export_panel"),
            ("Ctrl+T", "menu.theme_toggle"),
            ("Ctrl+,", "cfg.title"),
            ("Ctrl+=", "menu.zoom_in"),
            ("Ctrl+-", "menu.zoom_out"),
            ("Ctrl+0", "menu.zoom_reset"),
        ],
    ),
];

impl MarkDocs {
    /// 打开设置窗（标题栏 `⚙` 与 `Ctrl+,` 都走这里）
    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.show_settings = true;
        // 关联现状要跑 `reg query`：开窗时刷一次，之后只在切页/装机后刷
        self.refresh_assoc_cache();
        cx.notify();
    }

    /// 整块设置对话框。调用方把它挂在根节点最后，盖住正文。
    pub(crate) fn settings_dialog(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = *th();
        let tab = self.settings_tab;

        // 左列分类
        let mut nav = div()
            .flex()
            .flex_col()
            .gap_1()
            .w(px(168.0))
            .flex_none()
            .p_3();
        for t in SettingsTab::ALL {
            let active = t == tab;
            nav = nav.child(
                div()
                    .id(t.id())
                    .flex()
                    .items_center()
                    .h(px(34.0))
                    .px_3()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .text_sm()
                    .text_color(rgb(if active { th.accent } else { th.text }))
                    .bg(rgb(if active { th.code_bg } else { th.on_accent }))
                    .hover(|s| s.bg(rgb(th.code_bg)))
                    .child(t.title())
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        this.settings_tab = t;
                        // 关联现状要读注册表：切到那一页时刷一次，不放进绘制路径
                        if t == SettingsTab::Integration {
                            this.refresh_assoc_cache();
                        }
                        cx.notify();
                    })),
            );
        }

        // 右侧内容
        let body = match tab {
            SettingsTab::General => self.settings_general(cx),
            SettingsTab::Shortcuts => settings_shortcuts(),
            SettingsTab::Integration => self.settings_integration(cx),
            SettingsTab::About => self.settings_about(cx),
        };

        let panel = div()
            .id("md-settings-panel")
            // 面板必须自己吃掉点击：底下的正文会顺手把光标挪走
            .occlude()
            .w(px(860.0))
            .h(px(560.0))
            // 窗口被拉小的时候整块跟着缩：面板比窗口还高就会把底部的「关闭」裁掉
            .max_w(relative(0.94))
            .max_h(relative(0.92))
            .flex()
            .flex_col()
            .rounded(px(12.0))
            .bg(rgb(th.on_accent))
            .shadow_lg()
            .border_1()
            .border_color(rgb(th.status_sep))
            // 标题条
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .h(px(48.0))
                    .flex_none()
                    .border_b_1()
                    .border_color(rgb(th.status_sep))
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(th.text))
                            .child(i18n::t("cfg.title")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(th.muted))
                            .child(format!("MarkDocs {}", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            // 主体：左分类 + 右内容
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(nav.border_r_1().border_color(rgb(th.status_sep)))
                    .child(
                        div()
                            .id("md-cfg-body")
                            .flex()
                            .flex_col()
                            .gap_2()
                            .flex_1()
                            .min_w_0()
                            .p_4()
                            .overflow_hidden()
                            .child(body),
                    ),
            )
            // 底部
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .h(px(56.0))
                    .flex_none()
                    .border_t_1()
                    .border_color(rgb(th.status_sep))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(th.muted))
                            .child(i18n::t("set.hint")),
                    )
                    .child(
                        div()
                            .id("md-cfg-close")
                            .px_4()
                            .py_1()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .text_sm()
                            .text_color(rgb(th.on_accent))
                            .bg(rgb(th.accent))
                            .child(i18n::t("cfg.close"))
                            .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                this.show_settings = false;
                                cx.notify();
                            })),
                    ),
            );

        // 遮罩：点空白处关掉
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(th.mask))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                    this.show_settings = false;
                    cx.notify();
                }),
            )
            .child(panel)
            .into_any_element()
    }

    /// 通用：语言、字号、行距、主题样式、主题文件、语法标记、启动时自动检查更新
    fn settings_general(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let fs_now = fs();
        let ratio = line_ratio();
        let auto = update::auto_check_enabled();
        let theme_name =
            theme_file::active_name().unwrap_or_else(|| i18n::t("set.builtin").to_string());

        // 主题样式三选一：跟随系统 / 明色 / 暗色（和标题栏 ☀ 下拉是同一份状态）
        let mut theme_seg = div().flex().flex_row().gap_1();
        for m in [
            theme::ThemeMode::System,
            theme::ThemeMode::Light,
            theme::ThemeMode::Dark,
        ] {
            let picked = theme::mode() == m;
            theme_seg = theme_seg.child(
                div()
                    .id(format!("md-cfg-mode-{}", m.as_str()))
                    .px_3()
                    .py_1()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .text_sm()
                    .text_color(rgb(if picked { th().on_accent } else { th().text }))
                    .bg(rgb(if picked { th().accent } else { th().code_bg }))
                    .hover(|s| s.bg(rgb(th().status_sep)))
                    .child(match m {
                        theme::ThemeMode::System => i18n::t("set.system"),
                        theme::ThemeMode::Light => i18n::t("set.light"),
                        theme::ThemeMode::Dark => i18n::t("set.dark"),
                    })
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        this.set_theme_mode(m, cx);
                    })),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(settings_row(
                i18n::t("cfg.lang"),
                Some(i18n::current_name().to_string()),
                settings_button(
                    "md-cfg-lang",
                    i18n::t("set.next").to_string(),
                    cx,
                    |this, cx| this.cycle_lang(cx),
                ),
            ))
            .child(settings_row(
                i18n::t("set.font"),
                Some(format!("{fs_now:.0}")),
                div()
                    .flex()
                    .gap_1()
                    .child(settings_button(
                        "md-cfg-font-minus",
                        "A−".to_string(),
                        cx,
                        |this, cx| {
                            this.zoom_by(-1.0, cx);
                        },
                    ))
                    .child(settings_button(
                        "md-cfg-font-plus",
                        "A+".to_string(),
                        cx,
                        |this, cx| {
                            this.zoom_by(1.0, cx);
                        },
                    )),
            ))
            .child(settings_row(
                i18n::t("set.ratio"),
                Some(format!("{ratio:.2}×")),
                div()
                    .flex()
                    .gap_1()
                    .child(settings_button(
                        "md-cfg-ratio-minus",
                        "−".to_string(),
                        cx,
                        |this, cx| {
                            let r = line_ratio() - 0.05;
                            this.set_ratio_pref(r, cx);
                        },
                    ))
                    .child(settings_button(
                        "md-cfg-ratio-plus",
                        "+".to_string(),
                        cx,
                        |this, cx| {
                            let r = line_ratio() + 0.05;
                            this.set_ratio_pref(r, cx);
                        },
                    )),
            ))
            .child(settings_row(i18n::t("set.theme"), None, theme_seg))
            .child(settings_row(
                i18n::t("set.theme_file"),
                Some(theme_name),
                div()
                    .flex()
                    .gap_1()
                    .child(settings_button(
                        "md-cfg-theme-next",
                        i18n::t("set.next").to_string(),
                        cx,
                        |this, cx| {
                            this.cycle_theme(cx);
                        },
                    ))
                    .child(settings_button(
                        "md-cfg-theme-reload",
                        i18n::t("set.reload").to_string(),
                        cx,
                        |this, cx| {
                            this.reload_theme(cx);
                        },
                    )),
            ))
            .child(settings_row(
                i18n::t("cfg.markup"),
                Some(if markup_always() {
                    i18n::t("set.on").to_string()
                } else {
                    i18n::t("set.off").to_string()
                }),
                settings_button(
                    "md-cfg-markup",
                    if markup_always() {
                        i18n::t("set.off").to_string()
                    } else {
                        i18n::t("set.on").to_string()
                    },
                    cx,
                    |this, cx| this.toggle_markup_always(cx),
                ),
            ))
            .child(settings_row(
                i18n::t("cfg.auto_update"),
                Some(if auto {
                    i18n::t("set.on").to_string()
                } else {
                    i18n::t("set.off").to_string()
                }),
                settings_button(
                    "md-cfg-autoupdate",
                    if auto {
                        i18n::t("set.off")
                    } else {
                        i18n::t("set.on")
                    }
                    .to_string(),
                    cx,
                    |this, cx| this.toggle_auto_update(cx),
                ),
            ))
            .into_any_element()
    }

    /// 集成到操作系统：`.md` 文件关联的现状 + 装机 / 卸掉
    fn settings_integration(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // 现状走缓存：绘制路径不跑 `reg query`（关联状态只在开窗 / 切页 / 装机后刷新）
        let (installed, current) = self
            .assoc_cache
            .clone()
            .unwrap_or((assoc::is_registered(), assoc::system_md_progid()));
        // 系统的「默认应用」记在 UserChoice 里，带哈希写不进去；只能提示用户去系统设置改
        let hint = assoc::userchoice_hint(current.as_deref());
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(settings_row(
                i18n::t("cfg.assoc"),
                Some(
                    if installed {
                        i18n::t("cfg.assoc_on")
                    } else {
                        i18n::t("cfg.assoc_off")
                    }
                    .to_string(),
                ),
                div()
                    .flex()
                    .gap_1()
                    .child(settings_button(
                        "md-cfg-assoc-install",
                        i18n::t("cfg.assoc_install").to_string(),
                        cx,
                        |this, cx| this.install_assoc(cx),
                    ))
                    .child(settings_button(
                        "md-cfg-assoc-remove",
                        i18n::t("cfg.assoc_remove").to_string(),
                        cx,
                        |this, cx| this.remove_assoc(cx),
                    )),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(th().muted))
                    .child(i18n::t("cfg.assoc_tip").to_string()),
            )
            .when_some(hint, |col, hint| {
                col.child(div().text_xs().text_color(rgb(th().muted)).child(hint))
            })
            .into_any_element()
    }

    /// 关于：名称 / 版本 / 许可 / 主页 + 检查更新（更新源支持 CNB / Gitee / GitHub）
    fn settings_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let pref = update::source_pref();
        let phase = update::phase();

        // 四段式源选择：自动（CNB 优先）/ CNB / Gitee / GitHub
        let mut seg = div().flex().flex_row().gap_1();
        for (value, label) in [
            ("auto", i18n::t("cfg.source_auto")),
            ("cnb", "CNB"),
            ("gitee", "Gitee"),
            ("github", "GitHub"),
        ] {
            let picked = pref == value;
            let v = value.to_string();
            seg = seg.child(
                div()
                    .id(format!("md-cfg-src-{value}"))
                    .px_3()
                    .py_1()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .text_sm()
                    .text_color(rgb(if picked { th().on_accent } else { th().text }))
                    .bg(rgb(if picked { th().accent } else { th().code_bg }))
                    .hover(|s| s.bg(rgb(th().status_sep)))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        update::set_source_pref(&v);
                        crate::persist::ui_save();
                        this.status = Some(format!(
                            "{} {}",
                            i18n::t("cfg.source"),
                            if v == "github" {
                                "GitHub"
                            } else if v == "gitee" {
                                "Gitee"
                            } else if v == "cnb" {
                                "CNB"
                            } else {
                                i18n::t("cfg.source_auto")
                            }
                        ));
                        cx.notify();
                    })),
            );
        }

        let phase_text = match &phase {
            update::Phase::Idle => i18n::t("cfg.idle").to_string(),
            update::Phase::Checking => i18n::t("update.checking").to_string(),
            update::Phase::Downloading { ver } => i18n::fill(i18n::t("cfg.downloading"), "v", ver),
            update::Phase::Ready { ver, .. } => i18n::fill(i18n::t("update.ready"), "v", ver),
            update::Phase::Failed { msg } => i18n::fill(i18n::t("update.failed"), "e", msg),
        };
        let can_install = matches!(phase, update::Phase::Ready { .. });

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(th().text))
                    .child("MarkDocs"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(th().muted))
                    .child(i18n::t("cfg.tagline").to_string()),
            )
            .child(settings_row(
                i18n::fill_vars(
                    i18n::t("cfg.current_version"),
                    &[("v", env!("CARGO_PKG_VERSION"))],
                )
                .as_str(),
                None,
                div(),
            ))
            .child(settings_row(
                i18n::t("cfg.license"),
                None,
                div().text_sm().text_color(rgb(th().text)).child("MIT"),
            ))
            .child(settings_row(
                i18n::t("cfg.repo"),
                None,
                div()
                    .text_sm()
                    .text_color(rgb(th().accent))
                    .child("github.com/absln/markdocs · gitee.com/absln/markdocs · cnb.cool/absln/markdocs"),
            ))
            .child(div().h(px(1.0)).my_1().bg(rgb(th().status_sep)))
            .child(settings_row(i18n::t("cfg.source"), None, seg))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(th().muted))
                    .child(phase_text),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(settings_button(
                        "md-cfg-check",
                        i18n::t("cfg.check").to_string(),
                        cx,
                        |this, cx| this.check_update(cx),
                    ))
                    .child(settings_button_enabled(
                        "md-cfg-install",
                        i18n::t("cfg.install").to_string(),
                        can_install,
                        cx,
                        |this, window, cx| this.install_update(window, cx),
                    )),
            )
            .into_any_element()
    }
}

/// 一行设置：左标题 +（可选）当前值，右侧控件
fn settings_row(label: &str, hint: Option<String>, control: impl IntoElement) -> AnyElement {
    let mut left = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(
            div()
                .text_sm()
                .text_color(rgb(th().text))
                .child(label.to_string()),
        );
    if let Some(h) = hint {
        left = left.child(
            div()
                .text_xs()
                .text_color(rgb(th().muted))
                .overflow_hidden()
                .child(h),
        );
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .min_h(px(34.0))
        .child(left)
        .child(control)
        .into_any_element()
}

/// 一个普通按钮
fn settings_button(
    id: &'static str,
    label: String,
    cx: &mut Context<MarkDocs>,
    action: fn(&mut MarkDocs, &mut Context<MarkDocs>),
) -> AnyElement {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .cursor_pointer()
        .text_sm()
        .text_color(rgb(th().text))
        .bg(rgb(th().code_bg))
        .hover(|s| s.bg(rgb(th().status_sep)))
        .child(label)
        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
            action(this, cx);
            cx.notify();
        }))
        .into_any_element()
}

/// 需要窗口的按钮（安装更新要拿窗口去关自己）
fn settings_button_enabled(
    id: &'static str,
    label: String,
    enabled: bool,
    cx: &mut Context<MarkDocs>,
    action: fn(&mut MarkDocs, &mut Window, &mut Context<MarkDocs>),
) -> AnyElement {
    let base = div()
        .id(id)
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .text_sm()
        .text_color(rgb(if enabled { th().text } else { th().muted }))
        .bg(rgb(th().code_bg))
        .child(label);
    if !enabled {
        return base.into_any_element();
    }
    base.cursor_pointer()
        .hover(|s| s.bg(rgb(th().status_sep)))
        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
            action(this, window, cx);
            cx.notify();
        }))
        .into_any_element()
}

/// 快捷键页：只读表格。分两列——三组竖着排会撑出内容区（560 高的框减去头尾只剩 424）。
fn settings_shortcuts() -> AnyElement {
    let group_card = |group_key: &str, rows: &[(&str, &str)]| {
        let mut card = div().flex().flex_col().gap_1().child(
            div()
                .text_xs()
                .text_color(rgb(th().muted))
                .child(i18n::t(group_key).to_string()),
        );
        for (keys, label_key) in rows {
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .py(px(2.0))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(th().text))
                            .child(i18n::t(label_key).to_string()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px_2()
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(rgb(th().code_bg))
                            .text_xs()
                            .text_color(rgb(th().muted))
                            .child(keys.to_string()),
                    ),
            );
        }
        card
    };

    div()
        .flex()
        .flex_row()
        .gap_6()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .flex_1()
                .min_w_0()
                .child(group_card(SHORTCUTS[0].0, SHORTCUTS[0].1))
                .child(group_card(SHORTCUTS[1].0, SHORTCUTS[1].1)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .flex_1()
                .min_w_0()
                .child(group_card(SHORTCUTS[2].0, SHORTCUTS[2].1)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 快捷键表里每一条都必须是真绑定：键名不能空，说明键必须在文案表里存在
    #[test]
    fn shortcut_table_is_complete() {
        for (group, rows) in SHORTCUTS {
            assert!(!i18n::t(group).is_empty());
            assert!(!rows.is_empty(), "{group} 不能是空分组");
            for (keys, label) in *rows {
                assert!(keys.contains("Ctrl") || keys.contains("F"), "{keys}");
                assert!(!i18n::t(label).is_empty(), "{label}");
                assert_ne!(i18n::t(label), *label, "{label} 缺译文");
            }
        }
    }

    #[test]
    fn every_tab_has_a_title() {
        for t in SettingsTab::ALL {
            assert!(!t.title().is_empty());
            assert!(!t.id().is_empty());
        }
    }
}
