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

/// 设置窗左侧的分类。三项，顺序固定：
/// 通用 → 快捷键 → 关于（「关于」里放检查更新，更新源支持 CNB / GitHub）。
///
/// 「集成到操作系统」那一页已经去掉：`.md` 关联属于用户自己在系统里操作的事，
/// 程序只在命令行保留 `--register` / `--unregister` 给打包脚本用。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Shortcuts,
    About,
}

impl SettingsTab {
    const ALL: [SettingsTab; 3] = [
        SettingsTab::General,
        SettingsTab::Shortcuts,
        SettingsTab::About,
    ];

    fn title(self) -> &'static str {
        match self {
            SettingsTab::General => i18n::t("cfg.general"),
            SettingsTab::Shortcuts => i18n::t("cfg.shortcuts"),
            SettingsTab::About => i18n::t("cfg.about"),
        }
    }

    fn id(self) -> &'static str {
        match self {
            SettingsTab::General => "md-cfg-nav-general",
            SettingsTab::Shortcuts => "md-cfg-nav-shortcuts",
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
    /// 录制/改键的提示（冲突、必须带 Ctrl 之类）；「关于」页复制完也借这里报一句
    note: Option<String>,
    /// 「关于」页的更新源下拉展开着吗（点这一块外面就收）
    source_open: bool,
    /// 「通用」页的语言下拉展开着吗
    lang_open: bool,
}

impl SettingsWindow {
    fn new(app: WeakEntity<MarkDocs>, tab: SettingsTab, cx: &mut Context<Self>) -> Self {
        Self {
            app,
            tab,
            focus: cx.focus_handle(),
            recording: None,
            note: None,
            // 调试：`MARKDOCS_DEBUG_SOURCE_BOX=1` 让下拉开局就是展开态（截图验收用）
            source_open: std::env::var_os("MARKDOCS_DEBUG_SOURCE_BOX").is_some(),
            // 调试：`MARKDOCS_DEBUG_LANG_BOX=1` 同上，验语言下拉版式用
            lang_open: std::env::var_os("MARKDOCS_DEBUG_LANG_BOX").is_some(),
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
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                        this.tab = t;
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

        // —— 语言下拉 ——
        // 版式照 DbGlass 选项窗的「Interface language」：右边一个带 ▾ 的下拉框，
        // 点开列出全部语言（中/英 + langs 目录里的第三方），选中即切换。
        // 浮层挂页面最后一个子节点，`top` = 第一行高度，这样它画在下面几行之上。
        let cur_id = i18n::current();
        let lang_open = self.lang_open;
        let mut lang_panel = div()
            .absolute()
            .top(px(38.0))
            .right(px(0.0))
            .w(px(200.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(4.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(rgb(th().status_sep))
            .bg(rgb(th().page))
            .shadow_lg();
        for (id, name) in i18n::all() {
            let picked = id == cur_id;
            let weak = app.clone();
            let target = id.clone();
            lang_panel = lang_panel.child(
                div()
                    .id(format!("md-cfg-lang-item-{id}"))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(4.0))
                    .text_sm()
                    .text_color(rgb(if picked { th().text } else { th().muted }))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(th().code_bg)))
                    .child(name)
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(th().accent))
                            .child(if picked { "✓" } else { "" }),
                    )
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        this.lang_open = false;
                        if let Some(app) = weak.upgrade() {
                            app.update(cx, |app, cx| app.apply_lang(Some(target.clone()), cx));
                        }
                        cx.notify();
                    })),
            );
        }
        let lang_trigger = div()
            .id("md-cfg-lang")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w(px(200.0))
            .px_2()
            .py_1()
            .rounded(px(6.0))
            .border_1()
            .border_color(rgb(if lang_open {
                th().accent
            } else {
                th().status_sep
            }))
            .bg(rgb(th().page))
            .text_sm()
            .text_color(rgb(th().text))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(th().accent)))
            .child(i18n::current_name())
            .child(div().text_xs().text_color(rgb(th().muted)).child("▾"))
            .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                this.lang_open = !this.lang_open;
                cx.notify();
            }));

        div()
            .flex()
            .flex_col()
            .gap_3()
            .relative()
            .child(settings_row(i18n::t("cfg.lang"), None, lang_trigger))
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
            // 语言下拉放最后一个子节点：兄弟节点之后绘制，才不会被下面几行盖住
            .when(lang_open, |page| page.child(lang_panel))
            // 点这一页外面就收起下拉
            .on_mouse_down_out(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                if this.lang_open {
                    this.lang_open = false;
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// 关于：身份卡（图标 + 名称 + 版本徽标 + 一句话）+ GitHub 仓库行 +「软件更新」卡 +「更新日志」卡。
    ///
    /// 版式对齐 DbGlass 的选项窗：一张卡一件东西，分组标题用小号淡色字，进度条压在状态行下面。
    /// 更新源做成**下拉**而不是横排三段按钮——三项里永远只能选一个，横排按钮看起来像
    /// 「三个动作」，下拉才读得出「现在选的是哪一项」。
    fn page_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let th = *th();
        let pref = update::source_pref();
        let phase = update::phase();
        let app = self.app.clone();
        let version = update::current_version().to_string();

        // —— 更新源下拉 ——
        // 浮层挂在整张卡的**最后一个子节点**（`top` = 卡片内边距 + 触发按钮那一行），
        // 这样它画在状态行 / 按钮之上；塞进触发按钮里会被后面的兄弟节点盖住。
        // 卡片也不裁子元素（`about_card` 默认不裁），否则下拉展开会被卡片边界切掉。
        let open = self.source_open;
        let mut panel = div()
            .absolute()
            .top(px(44.0))
            .right(px(12.0))
            .w(px(168.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(4.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(rgb(th.status_sep))
            .bg(rgb(th.page))
            .shadow_lg();
        for (value, label) in [
            ("auto", i18n::t("cfg.source_auto")),
            ("cnb", "CNB"),
            ("github", "GitHub"),
        ] {
            let picked = pref == value;
            let v = value.to_string();
            let weak = app.clone();
            panel = panel.child(
                div()
                    .id(format!("md-cfg-src-item-{value}"))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(4.0))
                    .text_sm()
                    .text_color(rgb(if picked { th.text } else { th.muted }))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(th.code_bg)))
                    .child(label)
                    .child(div().text_xs().text_color(rgb(th.accent)).child(if picked {
                        "✓"
                    } else {
                        ""
                    }))
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        let changed = update::source_pref() != v;
                        update::set_source_pref(&v);
                        crate::persist::ui_save();
                        this.source_open = false;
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
                            // 换了源就按新源重查一次：状态行不能还挂着上一个源的结论
                            if changed {
                                app.update(cx, |app, cx| app.check_update(cx));
                            }
                        }
                        cx.notify();
                    })),
            );
        }

        let current_label = match pref.as_str() {
            "cnb" => "CNB".to_string(),
            "github" => "GitHub".to_string(),
            _ => i18n::t("cfg.source_auto").to_string(),
        };
        let trigger = div()
            .id("md-cfg-src-trigger")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w(px(168.0))
            .px_2()
            .py_1()
            .rounded(px(6.0))
            .border_1()
            .border_color(rgb(if open { th.accent } else { th.status_sep }))
            .bg(rgb(th.page))
            .text_sm()
            .text_color(rgb(th.text))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(th.accent)))
            .child(current_label)
            .child(div().text_xs().text_color(rgb(th.muted)).child("▾"))
            .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                this.source_open = !this.source_open;
                cx.notify();
            }));

        // —— 状态行 ——
        let (status_text, status_color) = match &phase {
            update::Phase::Idle => (i18n::t("cfg.idle").to_string(), th.muted),
            update::Phase::Checking => (i18n::t("update.checking").to_string(), th.muted),
            update::Phase::UpToDate { ver } => {
                (i18n::fill(i18n::t("update.latest"), "v", ver), th.muted)
            }
            update::Phase::Downloading { ver } => {
                (i18n::fill(i18n::t("cfg.downloading"), "v", ver), th.muted)
            }
            update::Phase::Ready { ver, .. } => {
                (i18n::fill(i18n::t("cfg.available"), "v", ver), th.accent)
            }
            update::Phase::Failed { msg } => {
                (i18n::fill(i18n::t("update.failed"), "e", msg), th.danger)
            }
        };

        // 进度条：只有真在下载时才画。字节数比百分比好判断卡在哪儿，
        // 所以「已收 / 总长」是主文案，百分比只是它的括注。
        let progress = matches!(phase, update::Phase::Downloading { .. }).then(|| {
            let (done, total) = update::progress();
            let percent = total
                .filter(|t| *t > 0)
                .map(|t| ((done.min(t) * 100) / t) as u32);
            let ratio = percent.map(|p| p as f32 / 100.0).unwrap_or(0.0);
            let caption = match (total, percent) {
                (Some(t), Some(p)) if t > 0 => i18n::fill_vars(
                    i18n::t("cfg.downloaded_of"),
                    &[
                        ("a", &update::format_bytes(done)),
                        ("b", &update::format_bytes(t)),
                        ("p", &p.to_string()),
                    ],
                ),
                _ => i18n::fill(i18n::t("cfg.downloaded"), "a", &update::format_bytes(done)),
            };
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .w_full()
                .max_w(px(360.0))
                .child(
                    div()
                        .h(px(4.0))
                        .w_full()
                        .rounded_full()
                        .bg(rgb(th.status_sep))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(ratio.max(0.02)))
                                .rounded_full()
                                .bg(rgb(th.accent)),
                        ),
                )
                .child(div().text_xs().text_color(rgb(th.muted)).child(caption))
        });

        // —— 按钮 ——
        // 「检查更新」在有包等着装 / 正在查正在下时让位：这两个状态下点它没有意义。
        let mut actions = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(about_action(
                "md-cfg-check",
                i18n::t("cfg.check").to_string(),
                false,
                !phase.is_busy() && !phase.is_available(),
                &app,
                cx,
                |app, cx| app.check_update(cx),
            ));
        if phase.is_available() {
            actions = actions.child(about_action(
                "md-cfg-install",
                i18n::t("cfg.install").to_string(),
                true,
                true,
                &app,
                cx,
                |app, cx| app.install_update(cx),
            ));
        }

        // —— 更新日志 ——
        // 手上这一版就说手上的；有新版本等着装就说那一版（装之前先看清带什么来）。
        let log_version = match &phase {
            update::Phase::Ready { ver, .. } => ver.clone(),
            _ => version.clone(),
        };
        let notes = crate::changelog::section_for(&log_version);
        let copy_text = notes.as_ref().map(|s| s.plain_text()).unwrap_or_default();
        let has_notes = !copy_text.trim().is_empty();

        let mut log_body = div().flex().flex_col().gap_1().w_full();
        if let Some(sec) = &notes {
            let heading = match &sec.date {
                Some(d) => format!("{}  {d}", sec.version),
                None => sec.version.clone(),
            };
            log_body = log_body.child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(th.text))
                    .child(heading),
            );
            for line in &sec.lines {
                log_body = log_body.child(match line {
                    crate::changelog::Line::Group(g) => div()
                        .mt_1()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(th.accent))
                        .child(g.clone()),
                    crate::changelog::Line::Bullet(b) => div()
                        .text_sm()
                        .text_color(rgb(th.text))
                        .child(format!("• {b}")),
                    crate::changelog::Line::Text(t) => {
                        div().text_sm().text_color(rgb(th.muted)).child(t.clone())
                    }
                });
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .child(about_section(i18n::t("cfg.about")))
            // 身份卡：图标 + 名字 + 版本徽标 + 一句话，再挂一行仓库地址
            .child(
                about_card()
                    // 只有这张卡把圆角外的子元素裁掉（仓库行贴着卡片下沿）；
                    // 下面「软件更新」卡不裁，否则更新源下拉展开时会被卡片边界切掉。
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .p_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_center()
                                    .w(px(44.0))
                                    .h(px(44.0))
                                    .rounded(px(10.0))
                                    .bg(rgb(th.accent))
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(th.on_accent))
                                    .child("MD"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_lg()
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(rgb(th.text))
                                                    .child("MarkDocs"),
                                            )
                                            .child(
                                                div()
                                                    .px(px(7.0))
                                                    .py(px(1.0))
                                                    .rounded(px(999.0))
                                                    .bg(rgb(th.page))
                                                    .text_xs()
                                                    .text_color(rgb(th.muted))
                                                    .child(i18n::fill(
                                                        i18n::t("cfg.changelog_version"),
                                                        "v",
                                                        &version,
                                                    )),
                                            )
                                            // 许可也做成徽标：以前单独占一行 `许可 MIT`，
                                            // 挪进身份卡之后不值得再开一行
                                            .child(
                                                div()
                                                    .px(px(7.0))
                                                    .py(px(1.0))
                                                    .rounded(px(999.0))
                                                    .bg(rgb(th.page))
                                                    .text_xs()
                                                    .text_color(rgb(th.muted))
                                                    .child("MIT"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(th.muted))
                                            .child(i18n::t("cfg.tagline")),
                                    ),
                            ),
                    )
                    .child(div().h(px(1.0)).w_full().bg(rgb(th.status_sep)))
                    .child(
                        div()
                            .id("md-cfg-github")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py(px(9.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(th.page)))
                            .child(div().text_sm().text_color(rgb(th.muted)).child("◆"))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(th.text))
                                    .child(i18n::t("cfg.repo_row")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_sm()
                                    .text_color(rgb(th.muted))
                                    .child("github.com/absln/markdocs"),
                            )
                            .child(div().text_sm().text_color(rgb(th.muted)).child("›"))
                            .on_click(|_: &gpui::ClickEvent, _, _| {
                                open_in_browser("https://github.com/absln/markdocs");
                            }),
                    ),
            )
            .child(about_section(i18n::t("cfg.updates")))
            .child(
                about_card()
                    .relative()
                    .child(div().px_3().pt_3().child(settings_row(
                        i18n::t("cfg.source"),
                        None,
                        trigger,
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap_3()
                            .p_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(status_color))
                                            .child(status_text),
                                    )
                                    .children(progress),
                            )
                            .child(actions),
                    )
                    .child(
                        div()
                            .px_3()
                            .pb_3()
                            .text_xs()
                            .text_color(rgb(th.muted))
                            .child(i18n::t("cfg.source_tip")),
                    )
                    // 下拉放最后一个子节点：兄弟节点之后绘制，才不会被状态行盖住
                    .when(open, |card| card.child(panel))
                    // 点这张卡外面就收起下拉，别让它一直挂在那儿
                    .on_mouse_down_out(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                        if this.source_open {
                            this.source_open = false;
                            cx.notify();
                        }
                    })),
            )
            .when(has_notes, |page| {
                let to_copy = copy_text.clone();
                page.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .child(about_section(i18n::t("cfg.changelog")))
                        .child(
                            div()
                                .id("md-cfg-changelog-copy")
                                .px_2()
                                .py_1()
                                .rounded(px(4.0))
                                .text_xs()
                                .text_color(rgb(th.muted))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(th.text)).bg(rgb(th.code_bg)))
                                .child(i18n::t("cfg.copy"))
                                .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                                    crate::clipboard::write_text(cx, &to_copy);
                                    this.note = Some(i18n::t("cfg.copied").to_string());
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    about_card().child(
                        div()
                            .id("md-cfg-changelog")
                            .flex()
                            .flex_col()
                            .w_full()
                            .max_h(px(240.0))
                            .p_3()
                            .overflow_y_scroll()
                            .child(log_body),
                    ),
                )
            })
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
                            // 改键 / 复制更新日志这类一次性反馈借这一行：设置窗没有状态栏
                            .child(
                                self.note
                                    .clone()
                                    .unwrap_or_else(|| i18n::t("set.hint").to_string()),
                            ),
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
    pub(crate) fn open_settings(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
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
                    // 开窗顺序是「先让窗口可见，再出首帧」，而 DirectComposition 窗口在首帧
                    // 提交前表面是空的，会透出后面的窗口。先 cloak，首帧画完再摘。
                    window_chrome::set_cloaked(window, true);
                    // 这里也不能 `activate_window()`：此刻窗口还没定位完，激活会让它先按
                    // 默认位置露一下再跳到居中位置。激活挪到首帧之后。
                    let view = cx.new(|cx| SettingsWindow::new(for_view.clone(), tab, cx));
                    let focus = view.read(cx).focus.clone();
                    window.focus(&focus, cx);
                    // 与主窗同一套宿主：Root 才有 Dialog / Tooltip / 通知层
                    cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
                },
            );
            // `open_window` 返回 Task：丢掉就等于取消开窗，所以必须等它并记下句柄
            cx.spawn(async move |cx| {
                let opened = opened.await;
                // 兜底：正常情况下首帧回调会摘掉 cloak，万一那一帧没来（窗口在首帧前被关掉
                // 之类的），这里保证窗口不会永远隐身。
                let for_guard = opened.as_ref().ok().copied();
                let guarded = cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(500))
                        .await;
                    if let Some(handle) = for_guard {
                        handle
                            .update(cx, |_, window, _| window_chrome::set_cloaked(window, false))
                            .ok();
                    }
                });
                guarded.detach();
                let _ = cx.update(|cx| {
                    for_store.update(cx, |app, cx| {
                        match opened {
                            Ok(handle) => {
                                // 首帧渲染完再「现身 + 激活」：窗口出现时内容已经画好
                                handle
                                    .update(cx, |_, window, _| {
                                        window.on_next_frame(|window, _| {
                                            window_chrome::set_cloaked(window, false);
                                            window.activate_window();
                                        });
                                    })
                                    .ok();
                                app.settings_window = Some(handle);
                            }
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

/// 「关于」页的按钮：`primary` 是那个「装还是不装」的主按钮（强调色实心），
/// 另一类是描边次要按钮。禁用态统一成淡边 + 灰字，仍然看得出是个按钮。
///
/// 为什么不复用 [`settings_button`]：它靠「比页面底稍亮一点的底色」立住形，
/// 放进「关于」页那种和按钮同色的卡里就彻底看不出是个按钮了。
fn about_action(
    id: &'static str,
    label: String,
    primary: bool,
    enabled: bool,
    app: &WeakEntity<MarkDocs>,
    cx: &mut Context<SettingsWindow>,
    action: impl Fn(&mut MarkDocs, &mut Context<MarkDocs>) + 'static,
) -> AnyElement {
    let th = *th();
    let base = div()
        .id(id)
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .text_sm()
        .child(label);
    if !enabled {
        return base
            .border_1()
            .border_color(rgb(th.status_sep))
            .text_color(rgb(th.muted))
            .bg(rgb(th.page))
            .into_any_element();
    }
    let ready = if primary {
        base.text_color(rgb(th.on_accent))
            .bg(rgb(th.accent))
            .hover(|s| s.bg(rgb(th.accent_hover)))
    } else {
        base.text_color(rgb(th.text))
            .border_1()
            .border_color(rgb(th.status_sep))
            .bg(rgb(th.page))
            .hover(|s| s.border_color(rgb(th.accent)).text_color(rgb(th.accent)))
    };
    let weak = app.clone();
    ready
        .cursor_pointer()
        .on_click(cx.listener(move |_this, _: &gpui::ClickEvent, _, cx| {
            if let Some(app) = weak.upgrade() {
                app.update(cx, |app, cx| action(app, cx));
            }
            cx.notify();
        }))
        .into_any_element()
}

/// 「关于」页的一张卡：边框 + 圆角 + 卡片底色，和 DbGlass 的 `settings_card` 同一形状。
///
/// 默认**不裁**子元素：更新源下拉展开时要能压到卡片下沿上，裁了就只剩半截。
/// 需要裁圆角的那张卡（身份卡，仓库行贴着下沿）自己加 `.overflow_hidden()`。
fn about_card() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(8.0))
        .border_1()
        .border_color(rgb(th().status_sep))
        .bg(rgb(th().code_bg))
}

/// 分组小标题：小字号 + 半粗 + 淡色，读起来是标题而不是能点的链接
fn about_section(label: &str) -> AnyElement {
    div()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(th().muted))
        .child(label.to_string())
        .into_any_element()
}

/// 用系统浏览器打开一个地址（身份卡里的仓库行点下去就走这里）。
fn open_in_browser(url: &str) {
    #[cfg(target_os = "windows")]
    let spawned = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let spawned = std::process::Command::new("xdg-open").arg(url).spawn();
    let _ = spawned;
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
