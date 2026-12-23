//! 设置：**独立子窗口**（对齐 DbGlass 的 Options 窗）。
//!
//! 以前它是一个盖在主窗上的居中浮层，两个毛病都出在「浮层」这个形态上：
//! 1. 浮层只能让主窗重画——打开那一帧要跑 `.md` 关联检查（三次 `reg query`），整窗当场僵住；
//! 2. 浮层盖不到标题栏就没法关，盖到了就连最小化 / 最大化 / 关闭一起遮掉，
//!    用户看到的是「一开设置，窗口按钮全没了」。
//!
//! 换成独立窗口之后这两件事都不成立：开窗只是拉起第二个 HWND，主窗该画什么画什么；
//! 设置窗自带标题栏与三个窗口按钮（`window_chrome::window_buttons`），Esc / 「关闭」都能收。
//!
//! 状态怎么分：
//! - 视图状态（当前在哪一页）在 `SettingsWindow` 自己身上；
//! - 真正被改的东西（主题、字号、语言、关联、更新）都还在 `MarkDocs` 上，
//!   所以设置窗持一个 `WeakEntity<MarkDocs>`，按一下就把动作甩回主视图，
//!   主视图 `cx.notify()` 自己的窗口、设置窗 `cx.notify()` 自己——两边同一帧刷新。

use gpui::{
    AnyElement, App, Bounds, Context, Entity, FocusHandle, IntoElement, Render, WeakEntity, Window,
    WindowBounds, WindowOptions, div, px, rgb, size,
};

use crate::theme::{fs, line_ratio, markup_always, th};
use crate::update;
use crate::*;

/// 设置窗默认尺寸（逻辑像素）。880×640 和 DbGlass 的 860×620 同一量级：
/// 左边分类 172，右边正文还剩 700，八行设置不会挤成两行。
const SETTINGS_W: f32 = 880.0;
const SETTINGS_H: f32 = 640.0;
/// 再小就没法放「标签 + 右侧控件」了
const SETTINGS_MIN_W: f32 = 720.0;
const SETTINGS_MIN_H: f32 = 480.0;

/// 设置窗左侧的分类。四项，顺序固定：
/// 通用 → 快捷键 → 集成到操作系统 → 关于（「关于」里放检查更新，更新源支持 CNB / GitHub）。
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

/// 设置窗的视图。只持有「在哪一页」和焦点句柄，设置项本身都在 `MarkDocs` 上。
pub(crate) struct SettingsWindow {
    /// 主视图。窗口关掉时 `MarkDocs` 可能先没了，所以用弱引用。
    app: WeakEntity<MarkDocs>,
    tab: SettingsTab,
    focus: FocusHandle,
    /// 正在录制的动作 id（快捷键页点了一下键位之后，下一按键就绑给它）
    recording: Option<&'static str>,
    /// 录制/改键的提示（冲突、必须带 Ctrl 之类）
    note: Option<String>,
}

impl SettingsWindow {
    fn new(app: WeakEntity<MarkDocs>, tab: SettingsTab, cx: &mut Context<Self>) -> Self {
        Self {
            app,
            tab,
            focus: cx.focus_handle(),
            recording: None,
            note: None,
        }
    }

    fn markdocs(&self) -> Option<Entity<MarkDocs>> {
        self.app.upgrade()
    }

    /// 关设置窗：把主视图上的句柄清掉，再关这个窗口（句柄留着会指向已死的窗口）。
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(app) = self.markdocs() {
            app.update(cx, |app, _| app.settings_window = None);
        }
        window.remove_window();
    }

    /// 左列分类
    fn nav(&self, cx: &mut Context<Self>) -> AnyElement {
        let th = *th();
        let tab = self.tab;
        let mut nav = div()
            .flex()
            .flex_col()
            .gap_1()
            .w(px(172.0))
            .flex_none()
            .py_3()
            .px_2();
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
                    .bg(rgb(if active { th.code_bg } else { th.page }))
                    .hover(|s| s.bg(rgb(th.code_bg)))
                    .child(t.title())
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                        this.tab = t;
                        // 关联现状要读注册表：切到那一页时后台刷一次，不放绘制路径、也不卡点击
                        if t == SettingsTab::Integration
                            && let Some(app) = this.markdocs()
                        {
                            app.update(cx, |app, cx| app.refresh_assoc_cache_async(window, cx));
                        }
                        cx.notify();
                    })),
            );
        }
        nav.border_r_1()
            .border_color(rgb(th.status_sep))
            .into_any_element()
    }

    /// 通用：语言、字号、行距、主题样式、主题文件、语法标记、启动时自动检查更新
    fn page_general(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let fs_now = fs();
        let ratio = line_ratio();
        let auto = update::auto_check_enabled();
        let theme_name =
            theme_file::active_name().unwrap_or_else(|| i18n::t("set.builtin").to_string());
        let app = self.app.clone();

        // 主题样式三选一：跟随系统 / 明色 / 暗色（和标题栏 ☀ 下拉是同一份状态）
        let mut theme_seg = div().flex().flex_row().gap_1();
        for m in [
            theme::ThemeMode::System,
            theme::ThemeMode::Light,
            theme::ThemeMode::Dark,
        ] {
            let picked = theme::mode() == m;
            let weak = app.clone();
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
                    .on_click(cx.listener(move |_this, _: &gpui::ClickEvent, _, cx| {
                        if let Some(app) = weak.upgrade() {
                            app.update(cx, |app, cx| app.set_theme_mode(m, cx));
                        }
                        cx.notify();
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
                    &app,
                    cx,
                    |app, cx| app.cycle_lang(cx),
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
                        &app,
                        cx,
                        |app, cx| app.zoom_by(-1.0, cx),
                    ))
                    .child(settings_button(
                        "md-cfg-font-plus",
                        "A+".to_string(),
                        &app,
                        cx,
                        |app, cx| app.zoom_by(1.0, cx),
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
                        &app,
                        cx,
                        |app, cx| {
                            let r = line_ratio() - 0.05;
                            app.set_ratio_pref(r, cx);
                        },
                    ))
                    .child(settings_button(
                        "md-cfg-ratio-plus",
                        "+".to_string(),
                        &app,
                        cx,
                        |app, cx| {
                            let r = line_ratio() + 0.05;
                            app.set_ratio_pref(r, cx);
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
                        &app,
                        cx,
                        |app, cx| app.cycle_theme(cx),
                    ))
                    .child(settings_button(
                        "md-cfg-theme-reload",
                        i18n::t("set.reload").to_string(),
                        &app,
                        cx,
                        |app, cx| app.reload_theme(cx),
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
                    &app,
                    cx,
                    |app, cx| app.toggle_markup_always(cx),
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
                    &app,
                    cx,
                    |app, cx| app.toggle_auto_update(cx),
                ),
            ))
            .into_any_element()
    }

    /// 集成到操作系统：`.md` 文件关联的现状 + 装机 / 卸掉
    fn page_integration(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // 现状走缓存：绘制路径绝不跑 `reg query`。缓存还没回来（开窗/切页的头一两帧）
        // 就显示「检查中」，不要在绘制里补一次同步查询——那正是之前开设置卡顿的来源。
        let cached = self
            .markdocs()
            .map(|app| app.read(cx).assoc_cache.clone())
            .unwrap_or(None);
        let installed = cached
            .as_ref()
            .map(|(installed, _)| *installed)
            .unwrap_or(false);
        let state_text = if cached.is_none() {
            i18n::t("cfg.assoc_checking")
        } else if installed {
            i18n::t("cfg.assoc_on")
        } else {
            i18n::t("cfg.assoc_off")
        };
        // 系统的「默认应用」记在 UserChoice 里，带哈希写不进去；只能提示用户去系统设置改
        let hint = cached
            .as_ref()
            .and_then(|(_, current)| assoc::userchoice_hint(current.as_deref()));
        let app = self.app.clone();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(settings_row(
                i18n::t("cfg.assoc"),
                Some(state_text.to_string()),
                div()
                    .flex()
                    .gap_1()
                    .child(settings_button(
                        "md-cfg-assoc-install",
                        i18n::t("cfg.assoc_install").to_string(),
                        &app,
                        cx,
                        |app, cx| app.install_assoc(cx),
                    ))
                    .child(settings_button(
                        "md-cfg-assoc-remove",
                        i18n::t("cfg.assoc_remove").to_string(),
                        &app,
                        cx,
                        |app, cx| app.remove_assoc(cx),
                    )),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(th().muted))
                    .child(i18n::t("cfg.assoc_tip")),
            )
            .when_some(hint, |col, hint| {
                col.child(div().text_xs().text_color(rgb(th().muted)).child(hint))
            })
            .into_any_element()
    }

    /// 关于：名称 / 版本 / 许可 / 主页 + 检查更新（更新源支持 CNB / GitHub）
    fn page_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let pref = update::source_pref();
        let phase = update::phase();
        let app = self.app.clone();

        // 三段式源选择：自动（CNB 优先）/ CNB / GitHub
        let mut seg = div().flex().flex_row().gap_1();
        for (value, label) in [
            ("auto", i18n::t("cfg.source_auto")),
            ("cnb", "CNB"),
            ("github", "GitHub"),
        ] {
            let picked = pref == value;
            let v = value.to_string();
            let weak = app.clone();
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
                    .on_click(cx.listener(move |_this, _: &gpui::ClickEvent, _, cx| {
                        update::set_source_pref(&v);
                        crate::persist::ui_save();
                        let name = match v.as_str() {
                            "github" => "GitHub",
                            "cnb" => "CNB",
                            _ => i18n::t("cfg.source_auto"),
                        };
                        if let Some(app) = weak.upgrade() {
                            app.update(cx, |app, cx| {
                                app.status = Some(format!("{} {}", i18n::t("cfg.source"), name));
                                cx.notify();
                            });
                        }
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
                    .child(i18n::t("cfg.tagline")),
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
                    .child("github.com/absln/markdocs · cnb.cool/absln/markdocs"),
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
                        &app,
                        cx,
                        |app, cx| app.check_update(cx),
                    ))
                    .child(settings_button_enabled(
                        "md-cfg-install",
                        i18n::t("cfg.install").to_string(),
                        can_install,
                        &app,
                        cx,
                        |app, cx| app.install_update(cx),
                    )),
            )
            .into_any_element()
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = *th();
        let tab = self.tab;
        let nav = self.nav(cx);
        let body = match tab {
            SettingsTab::General => self.page_general(cx),
            SettingsTab::Shortcuts => settings_shortcuts(self.recording, self.note.as_deref(), cx),
            SettingsTab::Integration => self.page_integration(cx),
            SettingsTab::About => self.page_about(cx),
        };

        div()
            .id("md-settings-window")
            // 焦点放整窗：Esc 关窗靠它收键盘事件，按钮不抢焦点
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(th.page))
            .text_color(rgb(th.text))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                // 录制态：这一下按键归「改键」用，不许再触发 Esc 关窗之类的行为
                if let Some(id) = this.recording {
                    cx.stop_propagation();
                    let plain_escape = ev.keystroke.key == "escape"
                        && ev.keystroke.modifiers == gpui::Modifiers::none();
                    if plain_escape {
                        this.recording = None;
                        this.note = None;
                    } else if let Some(keys) = keymap::from_keystroke(&ev.keystroke) {
                        match keymap::set(id, &keys) {
                            Ok(()) => {
                                this.recording = None;
                                let label = keymap::def_of(id).map(|b| b.label).unwrap_or("");
                                this.note = Some(i18n::fill2(
                                    i18n::t("cfg.sc.done"),
                                    i18n::t(label),
                                    &keymap::pretty(&keys),
                                ));
                                rebind(cx);
                            }
                            // 冲突或键不对：留在录制态，直接再按一个组合就行
                            Err(msg) => this.note = Some(msg),
                        }
                    }
                    cx.notify();
                    return;
                }
                if ev.keystroke.key == "escape" {
                    this.close(window, cx);
                }
            }))
            // 标题栏：整行可拖，右边三个窗口按钮（最小化 / 最大化 / 关闭）
            .child(window_chrome::make_draggable(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px(window_chrome::TITLEBAR_H))
                    .w_full()
                    .flex_none()
                    .bg(rgb(th.outline_bg))
                    .border_b_1()
                    .border_color(rgb(th.status_sep))
                    .line_height(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .pl_3()
                            .child(div().text_xs().text_color(rgb(th.accent)).child("◆"))
                            .child(div().text_xs().text_color(rgb(th.muted)).child("MarkDocs"))
                            .child(div().text_xs().text_color(rgb(th.muted)).child("·"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th.text))
                                    .child(i18n::t("cfg.title")),
                            ),
                    )
                    .child(window_chrome::window_buttons(th)),
            ))
            // 主体：左分类 + 右内容（内容能滚：窗口被拉小也不会把最后几行裁掉）
            .child(
                div().flex().flex_row().flex_1().min_h_0().child(nav).child(
                    div().flex().flex_col().flex_1().min_w_0().min_h_0().child(
                        div()
                            .id("md-cfg-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(div().flex().flex_col().gap_2().p_4().child(body)),
                    ),
                ),
            )
            // 底部：提示 + 关闭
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
                            .on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| {
                                this.close(window, cx)
                            })),
                    ),
            )
    }
}

impl MarkDocs {
    /// 主窗要关了：把设置窗一并收掉。它是独立窗口，不跟着主窗走；
    /// 留着的话「关掉主窗」后进程还在，用户会以为没退干净。
    pub(crate) fn close_settings_window(&mut self, cx: &mut App) {
        if let Some(handle) = self.settings_window.take() {
            // 从主窗的关窗回调里直接关另一个窗口会重入 gpui 的窗口表，挪到下一拍
            cx.defer(move |cx: &mut App| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    /// 设置窗现在开着吗（标题栏 `⚙` 的高亮用）。句柄指向已关掉的窗口时算没开。
    pub(crate) fn settings_window_open(&self, cx: &App) -> bool {
        self.settings_window
            .as_ref()
            .map(|h| h.read(cx).is_ok())
            .unwrap_or(false)
    }

    /// 打开设置窗（标题栏 `⚙` / `Ctrl+,` / 菜单都走这里）。
    ///
    /// 已经开着就抬到最前，不再开第二个；句柄失效（用户拿 ✕ 关的）就当作没开。
    /// 开窗用 `cx.defer` 挪到下一拍：在「当前窗口的 update」里再开窗口会重入窗口借用。
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.settings_window.take() {
            let alive = handle
                .update(cx, |_, window, _| {
                    window.activate_window();
                    window.refresh();
                })
                .is_ok();
            if alive {
                self.settings_window = Some(handle);
                return;
            }
        }

        // `.md` 关联现状要读注册表（几次进程启动）：后台算，别摆在开窗路径上
        self.refresh_assoc_cache_async(window, cx);

        let weak = cx.weak_entity();
        let tab = self.settings_tab;
        cx.defer(move |cx: &mut App| {
            if weak.upgrade().is_none() {
                return;
            }
            let bounds = Bounds::centered(None, size(px(SETTINGS_W), px(SETTINGS_H)), cx);
            let for_view = weak.clone();
            let for_store = weak.clone();
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(SETTINGS_MIN_W), px(SETTINGS_MIN_H))),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some(format!("MarkDocs · {}", i18n::t("cfg.title")).into()),
                        appears_transparent: true,
                        traffic_light_position: None,
                    }),
                    ..Default::default()
                },
                move |window, cx| {
                    window_chrome::install_resize(window);
                    // `open_window` 不会把自己抬到前面，得手动激活一次
                    window.activate_window();
                    let view = cx.new(|cx| SettingsWindow::new(for_view.clone(), tab, cx));
                    let focus = view.read(cx).focus.clone();
                    window.focus(&focus, cx);
                    view
                },
            );
            // `open_window` 返回 Task：丢掉就等于取消开窗，所以必须等它并记下句柄
            cx.spawn(async move |cx| {
                let opened = opened.await;
                let _ = cx.update(|cx| {
                    for_store.update(cx, |app, cx| {
                        match opened {
                            Ok(handle) => app.settings_window = Some(handle),
                            Err(e) => app.status = Some(format!("设置窗打不开：{e}")),
                        }
                        cx.notify();
                    })
                });
            })
            .detach();
        });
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

/// 一个普通按钮：点了就把动作甩回 `MarkDocs`，然后两边的窗口各刷一帧。
fn settings_button(
    id: &'static str,
    label: String,
    app: &WeakEntity<MarkDocs>,
    cx: &mut Context<SettingsWindow>,
    action: impl Fn(&mut MarkDocs, &mut Context<MarkDocs>) + 'static,
) -> AnyElement {
    let weak = app.clone();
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
        .on_click(cx.listener(move |_this, _: &gpui::ClickEvent, _, cx| {
            if let Some(app) = weak.upgrade() {
                app.update(cx, |app, cx| {
                    action(app, cx);
                });
            }
            cx.notify();
        }))
        .into_any_element()
}

/// 可禁用的按钮（「安装更新」没有 Ready 的包时不能点）
fn settings_button_enabled(
    id: &'static str,
    label: String,
    enabled: bool,
    app: &WeakEntity<MarkDocs>,
    cx: &mut Context<SettingsWindow>,
    action: impl Fn(&mut MarkDocs, &mut Context<MarkDocs>) + 'static,
) -> AnyElement {
    if !enabled {
        return div()
            .id(id)
            .px_3()
            .py_1()
            .rounded(px(6.0))
            .text_sm()
            .text_color(rgb(th().muted))
            .bg(rgb(th().code_bg))
            .child(label)
            .into_any_element();
    }
    settings_button(id, label, app, cx, action)
}

/// 快捷键页：一张可改的键位表。
///
/// 每行「动作名 + 当前键」——点键位进入录制态（整窗 key_down 接管），
/// 按下的第一个带 Ctrl/Alt 的组合就绑给它；Esc 取消。冲突当场提示谁占着，
/// 不自动抢走别人的键（问都不问就改掉另一个动作，比不给改更烦）。
fn settings_shortcuts(
    recording: Option<&'static str>,
    note: Option<&str>,
    cx: &mut Context<SettingsWindow>,
) -> AnyElement {
    let th = *th();

    // 分组按表里第一次出现的顺序（文件 / 编辑 / 视图）
    let mut groups: Vec<(&'static str, Vec<&'static keymap::Bind>)> = Vec::new();
    for b in keymap::BINDS.iter().filter(|b| b.editable) {
        match groups.iter_mut().find(|(g, _)| *g == b.group) {
            Some((_, rows)) => rows.push(b),
            None => groups.push((b.group, vec![b])),
        }
    }

    let mut col_left: Vec<AnyElement> = Vec::new();
    let mut col_right: Vec<AnyElement> = Vec::new();
    for (gi, (group, rows)) in groups.into_iter().enumerate() {
        let mut card = div().flex().flex_col().gap_1().child(
            div()
                .text_xs()
                .text_color(rgb(th.muted))
                .child(i18n::t(group).to_string()),
        );
        for b in rows {
            let id = b.id;
            let rec_here = recording == Some(id);
            let keys = keymap::pretty(&keymap::keys_of(id));
            let chip_bg = if rec_here { th.accent } else { th.code_bg };
            let chip_fg = if rec_here { th.on_accent } else { th.text };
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
                            .text_color(rgb(th.text))
                            .child(i18n::t(b.label).to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .flex_none()
                            .when(keymap::is_custom(id), |r| {
                                r.child(
                                    div()
                                        .id(format!("md-sc-reset-{id}"))
                                        .px_1()
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(rgb(th.muted))
                                        .hover(|s| s.text_color(rgb(th.text)))
                                        .child("↺")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            keymap::reset(id);
                                            this.note = None;
                                            rebind(cx);
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .id(format!("md-sc-key-{id}"))
                                    .px_2()
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .bg(rgb(chip_bg))
                                    .text_xs()
                                    .text_color(rgb(chip_fg))
                                    .child(if rec_here {
                                        i18n::t("cfg.sc.recording").to_string()
                                    } else {
                                        keys
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.recording = if this.recording == Some(id) {
                                            None
                                        } else {
                                            Some(id)
                                        };
                                        this.note = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }
        if gi % 2 == 0 {
            col_left.push(card.into_any_element());
        } else {
            col_right.push(card.into_any_element());
        }
    }

    let mut left_col = div().flex().flex_col().gap_4().flex_1().min_w_0();
    for c in col_left {
        left_col = left_col.child(c);
    }
    let mut right_col = div().flex().flex_col().gap_4().flex_1().min_w_0();
    for c in col_right {
        right_col = right_col.child(c);
    }

    let mut head = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .text_xs()
                .text_color(rgb(th.muted))
                .child(i18n::t("cfg.sc.hint").to_string()),
        )
        .child(
            div()
                .id("md-sc-reset-all")
                .px_3()
                .py_1()
                .rounded(px(6.0))
                .cursor_pointer()
                .text_sm()
                .text_color(rgb(th.text))
                .bg(rgb(th.code_bg))
                .hover(|s| s.bg(rgb(th.status_sep)))
                .child(i18n::t("cfg.sc.reset_all").to_string())
                .on_click(cx.listener(move |this, _, _, cx| {
                    keymap::reset_all();
                    this.note = None;
                    rebind(cx);
                    cx.notify();
                })),
        );
    if let Some(n) = note {
        head = head.child(
            div()
                .text_xs()
                .text_color(rgb(th.accent))
                .child(n.to_string()),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(head)
        .child(
            div()
                .flex()
                .flex_row()
                .gap_6()
                .child(left_col)
                .child(right_col),
        )
        .into_any_element()
}

/// 改完键立刻重绑：`clear_key_bindings` 清空整张表，所以必须整表重来。
fn rebind(cx: &mut Context<SettingsWindow>) {
    cx.defer(|cx: &mut App| keymap::bind_all(cx));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每个分类都要有标题和 id（id 是点击区域的 key，空了两页会互相覆盖）
    #[test]
    fn every_tab_has_a_title() {
        for t in SettingsTab::ALL {
            assert!(!t.title().is_empty());
            assert!(!t.id().is_empty());
        }
    }
}
