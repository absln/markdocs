//! `impl Render for MarkDocs`：整个窗口的组件树。
//!
//! 只是「把状态摆成 UI」，不放业务逻辑；正文交给 `DocElement`（见 `draw.rs`）。

use gpui::{AnyElement, IntoElement, Render, Window, div, px, svg};

use crate::draw::*;
use crate::*;
impl Render for MarkDocs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 标题栏宽度钉死成「窗口可视宽度」：`w_full()` 会跟着父容器被正文撑宽
        // （章节按 760 版心排版，窗口一窄父容器就先溢出），右侧的窗口按钮会被推到可视区外。
        // gpui 0.3.0 的 `viewport_size()` 报的已经是**逻辑像素**（和布局同一套坐标），
        // 不要再除缩放比，否则 200% 屏上算出来的宽度只有一半，品牌区会被误判成「窄窗口」。
        let bar_w = px(f32::from(window.viewport_size().width));
        // 主题偏好是「跟随系统」时，每帧按窗口外观校准明暗（系统换主题能当场跟上）
        let system_dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        theme::follow_system(system_dark);
        // 模态对话框（关窗确认之类）由 kit 的 `Root` 托管：每帧把状态对齐到它的栈上
        self.sync_dialog(window, cx);
        // kit 的组件（对话框、开关、下拉）按它自己的主题上色，只有明 / 暗两档：
        // 跟着「现在实际画哪套配色」切，外置主题里的自定义颜色只影响自绘部分
        let kit_dark = theme::is_dark();
        if gpui_kit::component::Theme::global(cx).is_dark() != kit_dark {
            gpui_kit::component::Theme::change(
                if kit_dark {
                    gpui_kit::component::ThemeMode::Dark
                } else {
                    gpui_kit::component::ThemeMode::Light
                },
                Some(window),
                cx,
            );
        }
        // 空间不够时先让品牌名（纯装饰）让位，把宽度留给标签：
        // ☰ 图标 40 + 品牌 96 + 按钮 138 之后，标签区不足 300 就把品牌收起来。
        let menus_w = window_chrome::ICON_BTN_W
            * if self.project_title.is_empty() {
                1.0
            } else {
                2.0
            };
        // 更新入口：平时不占位，只有「有版本可装 / 正在下 / 出错 / 正在查」才出现
        let (upd_show, upd_text, upd_color, upd_w, upd_click) = match update::phase() {
            update::Phase::Ready { ver, .. } => {
                (true, Some(format!("v{ver}")), th().accent, 84.0, true)
            }
            update::Phase::Downloading { .. } => {
                let (got, total) = update::progress();
                let label = match total {
                    Some(t) if t > 0 => format!("{}%", got * 100 / t),
                    _ => String::new(),
                };
                (true, Some(label), th().muted, 60.0, false)
            }
            update::Phase::Failed { .. } => {
                (true, Some("重试".to_string()), th().muted, 60.0, true)
            }
            update::Phase::Checking => (true, None, th().muted, 32.0, false),
            update::Phase::UpToDate { .. } | update::Phase::Idle => {
                (false, None, th().muted, 0.0, false)
            }
        };
        let right_w = window_chrome::BUTTONS_W + window_chrome::ICON_BTN_W * 2.0 + upd_w;
        let f32_w = f32::from(bar_w);
        let brand = f32_w - menu::TITLE_W - menus_w - right_w >= 300.0;
        let narrow = !brand;
        // 脏内容节流写草稿（同一版本不写、两版间隔 ≥3 秒），崩溃后能恢复
        self.maybe_write_draft();
        // 停手后自动写回磁盘并留一份历史快照
        self.maybe_autosave(window, cx);
        // 光标换块了：把刚离开的那一块重新解析一遍（`**粗体**` 变加粗、
        // 段首 `# ` 变标题）。放在绘制之前，本帧画出来的就是渲染后的样子
        self.editor.settle_active();
        // 光标这块每次编辑后立即重新解析（同帧揭示，对齐 Typora）：
        // 未闭合的 `**粗` 解析器仍当字面，不会提前显形，只是闭合那一刻当场生效
        self.editor.settle_idle(std::time::Duration::ZERO);
        // 编号栏宽度跟着最长编号走（增删标题、改层级都会变），变了才重排
        self.apply_heading_numbers();
        // 打字机模式：光标换段就把那一段滚到视口正中（同一段内不反复拉扯，
        // 手动滚轮也照常能滚走，只有真的换段才回中）
        if crate::persist::typewriter() {
            let idx = self.editor.caret.block;
            if self.tw_block != Some(idx) {
                self.tw_block = Some(idx);
                self.center_caret();
            }
        }
        // 别的实例递过来的文件（双击第二个 .md 时走这里）：现在开成新标签。
        // `defer_in` 把动作推到本帧之后，避免在绘制中途改文档状态。
        for p in take_incoming() {
            let pb = std::path::PathBuf::from(p);
            cx.defer_in(window, move |v, window, cx| v.open_path(&pb, window, cx));
        }
        // 标题栏跟着「有无未保存改动」走，只在真的变了时才调一次系统 API
        let title = self.window_title();
        if title != self.title_cache {
            self.title_cache = title.clone();
            window.set_window_title(&title);
        }
        // 光标落在链接里时，状态栏直接报出目标地址（地址不在正文里，只能这样看到），
        // 末尾再补一句目标预览：网页给域名、本地 md 给前两行、文件夹给项数、图片给尺寸
        let link_hint = {
            let hit = self
                .editor
                .doc
                .blocks
                .get(self.editor.caret.block)
                .and_then(|b| {
                    b.links
                        .iter()
                        .find(|l| {
                            self.editor.caret.byte >= l.start && self.editor.caret.byte <= l.end
                        })
                        .cloned()
                });
            hit.map(|l| {
                if matches!(l.kind, markdocs_core::model::LinkKind::Wiki) {
                    return format!("双链 → {}（Ctrl+点击跳转）", l.href);
                }
                // 长地址截一下，状态栏不该被一条 URL 撑满
                let mut h: String = l.href.chars().take(52).collect();
                if h.len() < l.href.len() {
                    h.push('…');
                }
                match self.link_target_info_cached(&l.href) {
                    Some(extra) => format!("链接 → {h} · {extra}"),
                    None => format!("链接 → {h}"),
                }
            })
        };
        // 字数缓存：只在 revision 变化时重算。100 万字每帧全量数一遍足以把输入延迟拉起来。
        let words = if self.word_cache.0 == self.editor.revision {
            self.word_cache.1
        } else {
            let n = self.editor.word_count();
            self.word_cache = (self.editor.revision, n);
            n
        };
        let status_text = if self.palette.open {
            if self.path.is_none() {
                "快速打开：先保存当前文档才能按项目建索引 · Esc 关闭".to_string()
            } else {
                self.palette.status()
            }
        } else if self.replace_open {
            let n = self.search_hits.len();
            let cursor = if self.replace_focus == 1 { "▏" } else { "" };
            let find_mark = if self.replace_focus == 0 { "▏" } else { "" };
            if n == 0 {
                if self.search_query.is_empty() {
                    format!(
                        "替换 “{find_mark}” → “{}{cursor}” · 输入即找 · Tab 切换 · Esc 关闭",
                        self.replace_with
                    )
                } else {
                    format!(
                        "替换 “{}{find_mark}” → “{}{cursor}” · 无命中 · Tab 切换 · Esc 关闭",
                        self.search_query, self.replace_with
                    )
                }
            } else {
                format!(
                    "替换 “{}{find_mark}” → “{}{cursor}” · 命中 {}/{} · Enter 替换 · Ctrl+Enter 全部 · Tab 切换",
                    self.search_query,
                    self.replace_with,
                    self.search_cur + 1,
                    n
                )
            }
        } else if self.search_open {
            let n = self.search_hits.len();
            if n == 0 {
                format!("查找 “{}” · 无命中 · Esc 关闭", self.search_query)
            } else {
                format!(
                    "查找 “{}” · 命中 {}/{} · Enter 下一个 · Esc 关闭",
                    self.search_query,
                    self.search_cur + 1,
                    n
                )
            }
        } else if self.history_preview {
            i18n::t("history.preview").to_string()
        } else if self.is_dirty() {
            self.auto
                .hint()
                .map(|(t, _)| t)
                .unwrap_or_else(|| "● 未保存 · Ctrl+S 保存".to_string())
        } else if let Some((text, _)) = self.auto.hint() {
            text
        } else if let Some(h) = link_hint {
            h
        } else {
            self.status
                .clone()
                .unwrap_or_else(|| "Ctrl+S 保存".to_string())
        };
        let status_color = if self.search_open || self.replace_open {
            rgb(th().accent)
        } else if self.auto.hint().is_some_and(|(_, warn)| warn) || self.is_dirty() {
            rgb(th().dirty)
        } else {
            rgb(th().muted)
        };
        // 项目总字数：最多每 10 秒重算一次——项目根现在可能是整个仓库，扫盘的代价更大
        let project_words = if let Some(root) = self.project_root.clone() {
            let stale = self
                .project_words_at
                .map(|t| t.elapsed().as_secs() >= 10)
                .unwrap_or(true);
            if stale {
                self.project_words = status::project_word_count(&root);
                self.project_words_at = Some(std::time::Instant::now());
            }
            Some(self.project_words)
        } else {
            self.project_words_at = None;
            None
        };
        let words_summary = status::word_summary(words, project_words, self.is_dirty());
        let hint_shown = status::clip_hint(&status_text, 160);
        let this_entity = cx.entity();
        div()
            .track_focus(&self.focus_handle(cx))
            .key_context("MarkDocs")
            .cursor(CursorStyle::IBeam)
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(th().page))
            // 从资源管理器拖进窗口就打开：一次拖多个就每个开一个标签。
            // 拖进来的是文件夹时给一句明确提示——以前是把文件夹丢给 `open_path`，
            // 它读不出内容，界面毫无反应，看着就像「不支持拖拽」。
            // 拖拽回调只给 `&mut App`，所以先攒一个 Entity 句柄，靠 `update` 回到视图里改状态。
            .on_drop::<gpui::ExternalPaths>(move |paths, window, cx| {
                let dropped: Vec<std::path::PathBuf> = paths.paths().to_vec();
                this_entity.update(cx, |v, cx| {
                    let mut opened = 0usize;
                    let mut folder: Option<std::path::PathBuf> = None;
                    for p in dropped {
                        if p.is_dir() {
                            folder.get_or_insert(p);
                            continue;
                        }
                        v.open_path(&p, window, cx);
                        opened += 1;
                    }
                    if opened == 0 {
                        if let Some(d) = folder {
                            let name = d
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| d.display().to_string());
                            v.status = Some(format!(
                                "拖进来的是文件夹：请拖 .md 文件，或用 Ctrl+P 在《{name}》里找"
                            ));
                        }
                    }
                    cx.notify();
                });
            })
            .text_size(px(fs()))
            .line_height(px(fs() * theme::line_ratio()))
            .font_family(family())
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete_forward))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::toggle_bold))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::paste_plain))
            .on_action(cx.listener(Self::copy_markdown))
            .on_action(cx.listener(Self::copy_html))
            .on_action(cx.listener(Self::toggle_italic))
            .on_action(cx.listener(Self::toggle_inline_code))
            .on_action(cx.listener(Self::toggle_strike))
            .on_action(cx.listener(Self::insert_link))
            .on_action(cx.listener(Self::h1))
            .on_action(cx.listener(Self::h2))
            .on_action(cx.listener(Self::h3))
            .on_action(cx.listener(Self::h4))
            .on_action(cx.listener(Self::h5))
            .on_action(cx.listener(Self::h6))
            .on_action(cx.listener(Self::paragraph))
            .on_action(cx.listener(Self::heading_up))
            .on_action(cx.listener(Self::heading_down))
            .on_action(cx.listener(Self::clear_format))
            .on_action(cx.listener(Self::select_word))
            .on_action(cx.listener(Self::select_line))
            .on_action(cx.listener(Self::select_style))
            .on_action(cx.listener(Self::select_paragraph))
            .on_action(cx.listener(Self::move_block_up))
            .on_action(cx.listener(Self::move_block_down))
            .on_action(cx.listener(Self::move_section_up))
            .on_action(cx.listener(Self::move_section_down))
            .on_action(cx.listener(Self::insert_table))
            .on_action(cx.listener(Self::table_row_above))
            .on_action(cx.listener(Self::table_row_below))
            .on_action(cx.listener(Self::table_row_delete))
            .on_action(cx.listener(Self::table_col_left))
            .on_action(cx.listener(Self::table_col_right))
            .on_action(cx.listener(Self::table_col_delete))
            .on_action(cx.listener(Self::block_quote))
            .on_action(cx.listener(Self::block_bullet))
            .on_action(cx.listener(Self::block_ordered))
            .on_action(cx.listener(Self::block_task))
            .on_action(cx.listener(Self::insert_code_block))
            .on_action(cx.listener(Self::insert_divider))
            .on_action(cx.listener(Self::focus_mode))
            .on_action(cx.listener(Self::typewriter))
            .on_action(cx.listener(Self::zen_mode))
            .on_action(cx.listener(Self::fullscreen))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::find_prev_action))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::project_replace))
            .on_action(cx.listener(Self::replace_all))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::line_start))
            .on_action(cx.listener(Self::line_end))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::toggle_outline))
            .on_action(cx.listener(Self::outline_filter_start))
            .on_action(cx.listener(Self::toggle_theme))
            .on_action(cx.listener(Self::toggle_recent))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::zoom_reset))
            .on_action(cx.listener(Self::export_html))
            .on_action(cx.listener(Self::new_tab_action))
            .on_action(cx.listener(Self::close_tab_action))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(cx.listener(Self::toggle_palette))
            .on_action(cx.listener(Self::toggle_commands))
            .on_action(cx.listener(Self::toggle_export_panel))
            .on_action(cx.listener(Self::toggle_backlinks))
            .on_action(cx.listener(Self::open_rename))
            .on_action(cx.listener(Self::toggle_source))
            .on_action(cx.listener(Self::open_settings_action))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_click))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(|this, e: &gpui::ScrollEvent, _w, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(20.0)).y) as f64;
                this.scroll_by(-dy, cx);
            }))
            // 整行就是拖拽区（`HTCAPTION`）：菜单、按钮、项目名各自有 hitbox，会盖住它。
            .child(window_chrome::make_draggable(
                div()
                    .w(bar_w)
                    .h(px(window_chrome::TITLEBAR_H))
                    .flex()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .bg(rgb(th().outline_bg))
                    .border_b_1()
                    .border_color(rgb(th().status_sep))
                    // 根节点挂了正文的行距（17×1.6≈27），标题栏这些小图标和文字
                    // 不能跟着吃这么大行高，否则 32px 高的条里元素会顶到边。
                    .line_height(px(16.0))
                    // 左侧一组：☰ 菜单图标 + 品牌（固定宽，不参与分配）
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_none()
                            // ☰：三组菜单收进一个图标，尺寸和右边的主题 / 设置按钮一致
                            .child(
                                div()
                                    .id("md-menu-btn")
                                    .occlude()
                                    .w(px(window_chrome::ICON_BTN_W))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_sm()
                                    .bg(rgb(if self.menu_open {
                                        th().code_bg
                                    } else {
                                        th().outline_bg
                                    }))
                                    .text_color(rgb(if self.menu_open {
                                        th().accent
                                    } else {
                                        th().text
                                    }))
                                    .hover(|s| s.bg(rgb(th().code_bg)))
                                    .child("☰")
                                    .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        this.menu_open = !this.menu_open;
                                        this.theme_menu = false;
                                        if !this.menu_open {
                                            this.open_group = None;
                                            this.open_submenu = None;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .when(!self.project_title.is_empty(), |g| {
                                g.child(
                                    div()
                                        .id("md-nav-btn")
                                        .occlude()
                                        .w(px(window_chrome::ICON_BTN_W))
                                        .h_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_sm()
                                        .bg(rgb(if self.nav_open {
                                            th().code_bg
                                        } else {
                                            th().outline_bg
                                        }))
                                        .text_color(rgb(if self.nav_open {
                                            th().accent
                                        } else {
                                            th().muted
                                        }))
                                        .hover(|s| {
                                            s.bg(rgb(th().code_bg)).text_color(rgb(th().text))
                                        })
                                        .child("▤")
                                        .on_click(cx.listener(
                                            |this, _: &gpui::ClickEvent, _, cx| {
                                                this.toggle_nav(cx);
                                            },
                                        )),
                                )
                            })
                            .when(!narrow, |g| {
                                g.child(
                                    div()
                                        .w(px(menu::TITLE_W))
                                        .pl_3()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .overflow_hidden()
                                        .child(
                                            div().text_xs().text_color(rgb(th().accent)).child("◆"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(th().muted))
                                                .child("MarkDocs"),
                                        ),
                                )
                            }),
                    )
                    // 右侧一组：项目名（可选）+ 窗口按钮，靠右摆
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_none()
                            // 主题切换 + 设置：Chrome 式把常用开关摆在标题栏右端
                            // `occlude()`：整行是拖拽区（`HTCAPTION`），不加它命中测试会一路
                            // 落到整行上，按钮就成了「点了没反应」。
                            .when(upd_show, |d| {
                                d.child(
                                    div()
                                        .id("md-update-btn")
                                        .occlude()
                                        .h_full()
                                        .flex()
                                        .flex_none()
                                        .items_center()
                                        .justify_center()
                                        .gap_1()
                                        .px_2()
                                        .text_xs()
                                        .text_color(rgb(upd_color))
                                        .when(upd_click, |d| {
                                            d.cursor_pointer().hover(|s| s.bg(rgb(th().code_bg)))
                                        })
                                        .child(
                                            svg()
                                                .path("icons/update.svg")
                                                .size(px(14.0))
                                                .flex_none()
                                                .text_color(rgb(upd_color)),
                                        )
                                        .when_some(upd_text.clone(), |d, text| d.child(text))
                                        .when(upd_click, |d| {
                                            d.on_click(cx.listener(
                                                |this, _: &gpui::ClickEvent, _, cx| {
                                                    match update::phase() {
                                                        update::Phase::Ready { .. } => {
                                                            this.install_update(cx)
                                                        }
                                                        update::Phase::Failed { .. }
                                                        | update::Phase::UpToDate { .. }
                                                        | update::Phase::Idle => {
                                                            this.check_update(cx)
                                                        }
                                                        _ => {}
                                                    }
                                                },
                                            ))
                                        }),
                                )
                            })
                            .child(
                                div()
                                    .id("md-theme-toggle")
                                    .occlude()
                                    .w(px(window_chrome::ICON_BTN_W))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_sm()
                                    .bg(rgb(if self.theme_menu {
                                        th().code_bg
                                    } else {
                                        th().outline_bg
                                    }))
                                    .text_color(rgb(if self.theme_menu {
                                        th().accent
                                    } else {
                                        th().muted
                                    }))
                                    .hover(|s| s.bg(rgb(th().code_bg)).text_color(rgb(th().text)))
                                    // 跟随系统 ◐ / 明色 ☀ / 暗色 ☾
                                    .child(theme_glyph())
                                    .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        this.theme_menu = !this.theme_menu;
                                        this.menu_open = false;
                                        this.open_group = None;
                                        this.open_submenu = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("md-settings-btn")
                                    .occlude()
                                    .w(px(window_chrome::ICON_BTN_W))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(rgb(if self.settings_window_open(cx) {
                                        th().accent
                                    } else {
                                        th().muted
                                    }))
                                    .hover(|s| s.bg(rgb(th().code_bg)).text_color(rgb(th().text)))
                                    .child("⚙")
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, window, cx| {
                                            this.toggle_settings(window, cx);
                                        },
                                    )),
                            )
                            .child(window_chrome::window_buttons(*th())),
                    ),
            ))
            // 标签条：独立一行，样式与 FastCompare 一致——贴着内容的圆角「标签片」，
            // 不是等高分段标签；活动标签用内容底色，跟下面的正文连成一片。
            .child(if crate::persist::zen() {
                // 禅模式：标签条整条收掉，只留标题栏（菜单/主题/设置）+ 正文
                div().w(px(0.0)).h(px(0.0)).into_any_element()
            } else {
                let entries = self.tab_entries();
                // 拖标签时那条插入竖线：拖拽已经结束就自然不画（不用另外清状态）
                let hint = if cx.has_active_drag() {
                    self.tab_drop_hint
                } else {
                    None
                };
                // 标签从正文的左边界排起：有导航时让开导航宽度，没有时只留一个小边距
                let tab_left = if self.nav_visible() {
                    crate::persist::nav_w() + 8.0
                } else {
                    8.0
                };
                let mut strip = div()
                    .id("md-tabstrip")
                    .w(bar_w)
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_start()
                    .gap_1()
                    .pl(px(tab_left))
                    .pr_2()
                    .pt_1p5()
                    .bg(rgb(th().outline_bg))
                    .overflow_hidden()
                    // 拖到标签右侧空白处就是「放到末尾」
                    .on_drop(cx.listener(|this, d: &TabDrag, _w, cx| {
                        let at = this.tab_drop_hint;
                        this.drop_tab(d.from, at, cx);
                    }))
                    // 同标题栏：这里也要盖掉正文的 27px 行距，标签片才跟 FastCompare 一样高
                    .line_height(px(16.0))
                    // 滚轮（上下或左右都算）在标签之间循环切换
                    .on_scroll(cx.listener(|this, e: &gpui::ScrollEvent, _w, cx| {
                        let d = e.delta.pixel_delta(px(20.0));
                        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
                        let d = if dx.abs() > dy.abs() { dx } else { dy };
                        if d.abs() < 1.0 {
                            return;
                        }
                        let n = this.tabs.len();
                        if n < 2 {
                            return;
                        }
                        let next = if d < 0.0 {
                            (this.active_tab + 1) % n
                        } else {
                            (this.active_tab + n - 1) % n
                        };
                        this.switch_tab(next);
                        cx.notify();
                    }));
                for (i, (name, dirty)) in entries.into_iter().enumerate() {
                    let active = i == self.active_tab;
                    if hint == Some(i) {
                        strip = strip.child(crate::tab::drop_marker(i));
                    }
                    strip = strip.child(
                        div()
                            .id(format!("md-tab-{i}"))
                            .occlude()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .flex_none()
                            .overflow_hidden()
                            // 宽度跟着名字走，不写死：名字短就窄，名字长就宽到 name 的封顶
                            .min_w(px(72.0))
                            .px_1p5()
                            .py_1()
                            .rounded_t_md()
                            .border_1()
                            // 非活动片不画边：边框色给「标签条底色」而不是全透明——
                            // 透明边在 gpui 里会按黑描一圈，标签之间就多出黑发丝线
                            .border_color(rgb(if active {
                                th().status_sep
                            } else {
                                th().outline_bg
                            }))
                            .bg(rgb(if active { th().page } else { th().code_bg }))
                            .text_color(rgb(if active { th().text } else { th().outline_text }))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(th().code_bg)).text_color(rgb(th().text)))
                            .when(dirty, |c| {
                                c.child(div().text_xs().text_color(rgb(th().dirty)).child("●"))
                            })
                            .child(
                                div()
                                    .max_w(px(220.0))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_xs()
                                    .child(name.clone()),
                            )
                            // 每个标签自带 ×：只关这一格（与 FastCompare 同一套小按钮）
                            .child(
                                div()
                                    .id(format!("md-tab-x-{i}"))
                                    .occlude()
                                    .px_1()
                                    .rounded_sm()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .hover(|s| {
                                        s.bg(rgb(th().status_sep)).text_color(rgb(th().text))
                                    })
                                    .child("×")
                                    .on_click(cx.listener(
                                        move |this, _: &gpui::ClickEvent, window, cx| {
                                            // 别让点击冒泡到标签本体去切标签
                                            cx.stop_propagation();
                                            this.close_tab_at(i, window, cx);
                                        },
                                    )),
                            )
                            // 拖动标签本身可以把这一格挪到别的标签位置上
                            .on_drag(
                                TabDrag {
                                    from: i,
                                    name: name.clone(),
                                },
                                |v: &TabDrag, _, _, cx| {
                                    let n = v.name.clone();
                                    cx.new(|_| TabGhost { name: n })
                                },
                            )
                            // 拖到自己身上时按左右半区分「插在前面 / 后面」，给一条竖线
                            .on_drag_move::<TabDrag>(cx.listener(
                                move |this, e: &gpui::DragMoveEvent<TabDrag>, _w, cx| {
                                    let mid = e.bounds.origin.x + e.bounds.size.width / 2.0;
                                    let at = if e.event.position.x < mid { i } else { i + 1 };
                                    if this.tab_drop_hint != Some(at) {
                                        this.tab_drop_hint = Some(at);
                                        cx.notify();
                                    }
                                },
                            ))
                            .on_drop(cx.listener(move |this, d: &TabDrag, _window, cx| {
                                let at = this.tab_drop_hint.or(Some(i));
                                this.drop_tab(d.from, at, cx);
                            }))
                            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                                this.switch_tab(i);
                                cx.notify();
                            }))
                            // 鼠标中键点标签 = 关掉它（浏览器习惯）。
                            // 必须用 `on_aux_click`：gpui 只在元素注册了 aux 监听时
                            // 才记录非左键的按下，光挂 `on_mouse_down(Middle)` 收不到。
                            .on_aux_click(cx.listener(
                                move |this, ev: &gpui::ClickEvent, window, cx| {
                                    if !ev.is_middle_click() {
                                        return;
                                    }
                                    cx.stop_propagation();
                                    this.close_tab_at(i, window, cx);
                                },
                            )),
                    );
                }
                if hint == Some(self.tabs.len()) {
                    strip = strip.child(crate::tab::drop_marker(self.tabs.len()));
                }
                strip = strip.child(
                    div()
                        .id("md-tab-new")
                        .occlude()
                        .px_2()
                        .py_0p5()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .rounded_md()
                        .text_xs()
                        .text_color(rgb(th().muted))
                        .hover(|s| s.bg(rgb(th().code_bg)).text_color(rgb(th().text)))
                        .child("+")
                        .on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| {
                            this.new_tab(window, cx);
                        })),
                );
                strip.into_any_element()
            })
            // 主体是左右分栏：左项目导航（认到项目根才出现，可折叠）+ 右编辑区
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(if self.nav_visible() && !crate::persist::zen() {
                        let cur = self.path.clone();
                        // 宽度可拖（见下面的分隔条）：用持久化里的值，不再写死
                        let mut col = div()
                            .w(px(crate::persist::nav_w()))
                            .h_full()
                            .flex()
                            .flex_col()
                            .pb(px(6.0))
                            .bg(rgb(th().outline_bg))
                            .border_r_1()
                            .border_color(rgb(th().status_sep))
                            .overflow_hidden()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            // 头部：两个标签页（项目 / 大纲）+ 收起。项目树和大纲共用这一栏，
                            // 点哪个标签就只显示哪个，一次占满整栏宽度
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_end()
                                    .flex_none()
                                    .h(px(28.0))
                                    .gap_1()
                                    .border_b_1()
                                    .border_color(rgb(th().status_sep))
                                    .child(
                                        div()
                                            .id("md-pane-project")
                                            .occlude()
                                            .px_2()
                                            .py_1()
                                            .rounded_t(px(5.0))
                                            .cursor_pointer()
                                            .text_sm()
                                            .when(self.nav_pane == 0, |d| {
                                                d.font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(th().text))
                                                    .border_b_2()
                                                    .border_color(rgb(th().accent))
                                            })
                                            .when(self.nav_pane != 0, |d| {
                                                d.text_color(rgb(th().muted)).hover(|s| {
                                                    s.text_color(rgb(th().text))
                                                        .bg(rgb(th().code_bg))
                                                })
                                            })
                                            .child("项目")
                                            .on_click(cx.listener(
                                                |this, _: &gpui::ClickEvent, _, cx| {
                                                    this.set_nav_pane(0, cx);
                                                },
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("md-pane-outline")
                                            .occlude()
                                            .px_2()
                                            .py_1()
                                            .rounded_t(px(5.0))
                                            .cursor_pointer()
                                            .text_sm()
                                            .when(self.nav_pane == 1, |d| {
                                                d.font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(th().text))
                                                    .border_b_2()
                                                    .border_color(rgb(th().accent))
                                            })
                                            .when(self.nav_pane != 1, |d| {
                                                d.text_color(rgb(th().muted)).hover(|s| {
                                                    s.text_color(rgb(th().text))
                                                        .bg(rgb(th().code_bg))
                                                })
                                            })
                                            .child("大纲")
                                            .on_click(cx.listener(
                                                |this, _: &gpui::ClickEvent, _, cx| {
                                                    this.set_nav_pane(1, cx);
                                                },
                                            )),
                                    )
                                    .child(div().flex_1()),
                            );
                        // 大纲页：标题层级列表，点一行跳到那一块
                        if self.nav_pane == 1 {
                            let rows = self.outline_rows();
                            let top_block = self.editor.layout.block_at(self.editor.scroll);
                            let active = crate::outline::outline_active(&rows, top_block);
                            let filtering =
                                self.outline_filter_on || !self.outline_filter.is_empty();
                            if filtering {
                                let word = if self.outline_filter.is_empty() {
                                    "输入关键词…".to_string()
                                } else {
                                    self.outline_filter.clone()
                                };
                                let mark = if self.outline_filter_on { "▌" } else { "" };
                                col = col.child(
                                    div()
                                        .px_3()
                                        .py_1()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(format!("过滤 {word}{mark}")),
                                );
                            }
                            if rows.is_empty() {
                                col = col.child(
                                    div()
                                        .px_3()
                                        .py_2()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(if filtering {
                                            "没有匹配的标题"
                                        } else {
                                            "本篇还没有标题"
                                        }),
                                );
                            }
                            let mut list = div().flex().flex_col().flex_1().min_h_0();
                            // 面板与正文共用一套折叠态：折起一节是同一件事
                            let folded_rows: std::collections::HashSet<usize> = rows
                                .iter()
                                .enumerate()
                                .filter(|(_, (idx, _, _))| self.editor.is_section_folded(*idx))
                                .map(|(i, _)| i)
                                .collect();
                            for (i, has_child, is_folded) in
                                crate::outline::outline_visible(&rows, &folded_rows)
                            {
                                let (idx, level, text) = &rows[i];
                                let is_active = active == Some(i);
                                let depth = (*level).clamp(1, 3) as f32;
                                let target = *idx;
                                let marker = if !has_child {
                                    "  "
                                } else if is_folded {
                                    "▸ "
                                } else {
                                    "▾ "
                                };
                                let row = div()
                                    .id(format!("md-outline-{i}"))
                                    .pl(px(8.0 + (depth - 1.0) * 12.0))
                                    .pr_2()
                                    .py_1()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .text_xs()
                                    .text_color(rgb(if is_active {
                                        th().accent
                                    } else {
                                        th().outline_text
                                    }))
                                    .bg(rgb(if is_active {
                                        th().code_bg
                                    } else {
                                        th().outline_bg
                                    }))
                                    .child(
                                        div()
                                            .id(format!("md-outline-toggle-{i}"))
                                            .w(px(14.0))
                                            .flex_none()
                                            .text_color(rgb(th().muted))
                                            .child(marker)
                                            .when(has_child, |d| {
                                                d.cursor_pointer().on_click(cx.listener(
                                                    move |this, _: &gpui::ClickEvent, _, cx| {
                                                        this.toggle_fold_at(target, cx);
                                                    },
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(text.clone()),
                                    );
                                list = list.child(row.cursor_pointer().on_click(cx.listener(
                                    move |this, _: &gpui::ClickEvent, _, cx| {
                                        this.jump_to_heading(target, cx);
                                    },
                                )));
                            }
                            col = col.child(list);
                        }
                        // 项目页：文件树
                        if self.nav_pane == 0 {
                            for (i, e) in self.nav_nodes.iter().enumerate() {
                                let active = !e.is_dir && cur.as_deref() == Some(e.path.as_path());
                                let row = div()
                                    .id(format!("md-nav-{i}"))
                                    .pl(px(12.0 + e.depth as f32 * 12.0))
                                    .pr_2()
                                    .py_1()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .text_sm()
                                    .text_color(rgb(if active {
                                        th().accent
                                    } else if e.is_dir {
                                        th().muted
                                    } else {
                                        th().outline_text
                                    }))
                                    .bg(rgb(if active {
                                        th().code_bg
                                    } else {
                                        th().outline_bg
                                    }))
                                    // 单行 + 省略号：名字再长也只在自己的栏里截断，
                                    // 不能像以前那样撑出去压到正文上
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(if e.is_dir {
                                                format!("▸ {}", e.name)
                                            } else {
                                                e.name.clone()
                                            }),
                                    );
                                if e.is_dir {
                                    col = col.child(row);
                                } else {
                                    let p = e.path.clone();
                                    col = col.child(
                                        row.cursor_pointer()
                                            .hover(|s| s.bg(rgb(th().code_bg)))
                                            .on_click(cx.listener(
                                                move |this, _: &gpui::ClickEvent, window, cx| {
                                                    this.open_path(&p, window, cx);
                                                },
                                            )),
                                    );
                                }
                            }
                            if self.nav_nodes.is_empty() {
                                col = col.child(
                                    div()
                                        .px_3()
                                        .py_2()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(if self.project_root.is_some() {
                                            "项目里还没有 Markdown 文件"
                                        } else {
                                            "当前文件不在项目里，项目树为空"
                                        }),
                                );
                            }
                        }
                        col
                    } else {
                        div()
                    })
                    // 分隔条：拖它改左侧面板宽度（面板从窗口左边起算，鼠标 x 就是宽度）
                    .child(if self.nav_visible() {
                        div()
                            .id("md-nav-grip")
                            .w(px(5.0))
                            .h_full()
                            .flex_none()
                            .cursor(CursorStyle::ResizeLeftRight)
                            .hover(|s| s.bg(rgb(th().accent)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                                    this.nav_resizing = true;
                                    cx.stop_propagation();
                                }),
                            )
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            // 正文和状态栏上下分栏：状态栏占自己的一行，不再浮在正文上
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    // 标签栏占了顶部一条，正文这栏要自己撑满剩下高度
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            // 正文自己按源坐标绘制，超出可视区必须裁掉，否则会压到状态栏上
                                            .overflow_hidden()
                                            .child(DocElement { view: cx.entity() }),
                                    )
                                    .child(if crate::persist::zen() {
                                        div().into_any_element()
                                    } else {
                                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_3()
                            .py_1()
                            // 通栏不透明：正文末尾超出可视区的那截由这条状态栏盖住
                            .bg(rgb(th().page))
                            .border_t_1()
                            .border_color(rgb(th().status_sep))
                            // 左栏开关（照 DbGlass：状态栏最左一个小图标，开着时高亮）
                            .child(
                                div()
                                    .id("md-status-nav")
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .px_1()
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(rgb(if self.nav_open {
                                        th().accent
                                    } else {
                                        th().muted
                                    }))
                                    .hover(|s| {
                                        s.bg(rgb(th().code_bg)).text_color(rgb(th().text))
                                    })
                                    .child("▤")
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, _, cx| {
                                            this.toggle_nav(cx);
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .text_color(status_color)
                                    .child(hint_shown),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    // 只读角标：内容改不了，状态栏得先说明白
                                    .when_some(
                                        status::read_only_badge(self.editor.read_only),
                                        |c, text| {
                                            c.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(th().accent))
                                                    .child(text),
                                            )
                                        },
                                    )
                                    // 当前章节与阅读时长：光标在哪一节、这一篇要读多久
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(th().muted))
                                            .child(status::location(
                                                self.editor.heading_at().as_deref(),
                                                words,
                                            )),
                                    )
                                    // 字数与保存状态：本篇 / 项目 / 存没存
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(if self.is_dirty() {
                                                th().dirty
                                            } else {
                                                th().muted
                                            }))
                                            .child(words_summary),
                                    )
                                    // 「反馈」：状态栏右侧的常驻入口，点了拉起默认邮件客户端。
                                    // 这里没有内嵌反馈表单，也不上报任何数据——发不发、说什么由人决定。
                                    .child(
                                        div()
                                            .id("md-feedback")
                                            .text_sm()
                                            .text_color(rgb(th().muted))
                                            .cursor_pointer()
                                            .hover(|s| s.text_color(rgb(th().accent)))
                                            .child("反馈")
                                            .on_click(cx.listener(
                                                |this, _: &gpui::ClickEvent, _, cx| {
                                                    let subject = format!(
                                                        "MarkDocs 反馈（v{}）",
                                                        env!("CARGO_PKG_VERSION")
                                                    );
                                                    let url = format!(
                                                        "mailto:hi@markdocs.dev?subject={}",
                                                        urlencode(&subject)
                                                    );
                                                    match std::process::Command::new("cmd")
                                                        .args(["/C", "start", "", &url])
                                                        .spawn()
                                                    {
                                                        Ok(_) => {
                                                            this.status =
                                                                Some("已打开邮件客户端".into())
                                                        }
                                                        Err(e) => {
                                                            this.status = Some(format!(
                                                                "打不开邮件客户端：{e}"
                                                            ))
                                                        }
                                                    }
                                                    cx.notify();
                                                },
                                            )),
                                    ),
                            )
                            .into_any_element()
                                    }),
                            ),
                    ),
            )
            // 顶部菜单下拉：☰ 一个图标 → 三组（文件 / 编辑 / 视图）→ 组内条目
            // 两级而不是一张长列表：34 条平铺会撑出窗高，而在可滚动容器里
            // 「导出 ▸」那种贴行浮层会被 overflow 裁掉。
            .child(if self.menu_open {
                let mut panel = div()
                    .id("md-menu-panel")
                    .occlude()
                    .w(px(menu::PANEL_W))
                    .py_1()
                    .rounded(px(8.0))
                    .bg(rgb(th().on_accent))
                    .border_1()
                    .border_color(rgb(th().status_sep))
                    .shadow_lg()
                    // 浮层不继承正文 1.75 倍行高，否则条目又高又稀，小窗口会溢出
                    .line_height(px(20.0))
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                for (gi, mid) in menu::MENUS.iter().enumerate() {
                    let mid = *mid;
                    let open_here = self.open_group == Some(gi);
                    let mut row = div()
                        .id(format!("md-menu-group-{gi}"))
                        .px_3()
                        .h(px(30.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .cursor_pointer()
                        .text_sm()
                        .text_color(rgb(if open_here { th().accent } else { th().text }))
                        .when(open_here, |r| r.bg(rgb(th().code_bg)))
                        .hover(|s| s.bg(rgb(th().code_bg)))
                        .child(mid.name())
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(th().muted))
                                .child(if open_here { "▾" } else { "▸" }),
                        )
                        .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                            if *hovered && this.open_group != Some(gi) {
                                this.open_group = Some(gi);
                                this.open_submenu = None;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                            this.open_group = if this.open_group == Some(gi) {
                                None
                            } else {
                                Some(gi)
                            };
                            this.open_submenu = None;
                            cx.notify();
                        }));
                    if open_here {
                        let mut group_panel = div()
                            .id("md-menu-group-panel")
                            .occlude()
                            .w(px(menu::PANEL_W))
                            .py_1()
                            .rounded(px(8.0))
                            .bg(rgb(th().on_accent))
                            .border_1()
                            .border_color(rgb(th().status_sep))
                            .shadow_lg()
                            .line_height(px(20.0))
                            .flex()
                            .flex_col()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                        for (i, it) in menu::items(mid).iter().enumerate() {
                            if it.sep_before() {
                                group_panel = group_panel
                                    .child(div().h(px(1.0)).my_1().bg(rgb(th().status_sep)));
                            }
                            let label = it.label();
                            let shortcut = it.shortcut();
                            let mut irow = div()
                                .id(format!("md-menu-item-{gi}-{i}"))
                                .px_3()
                                .h(px(30.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_4()
                                .cursor_pointer()
                                .text_sm()
                                .text_color(rgb(th().text))
                                .hover(|s| s.bg(rgb(th().code_bg)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .child(label.to_string()),
                                );
                            if let Some(children) = it.children() {
                                // 子菜单行（导出）：右侧一个 ▸，悬停或点击展开
                                let sub_here = self.open_submenu == Some(i);
                                if sub_here {
                                    irow = irow.bg(rgb(th().code_bg));
                                }
                                irow = irow
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(th().muted))
                                            .child(if sub_here { "▾" } else { "▸" }),
                                    )
                                    .on_hover(cx.listener(
                                        move |this, hovered: &bool, _window, cx| {
                                            if *hovered && this.open_submenu != Some(i) {
                                                this.open_submenu = Some(i);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .on_click(cx.listener(
                                        move |this, _: &gpui::ClickEvent, _window, cx| {
                                            this.open_submenu = if this.open_submenu == Some(i) {
                                                None
                                            } else {
                                                Some(i)
                                            };
                                            cx.notify();
                                        },
                                    ));
                                if sub_here {
                                    // 贴在这一行右上角：靠「第几行 × 行高」推算会跟真实字体行高对不上
                                    let mut sub_panel = div()
                                        .id("md-submenu-panel")
                                        .occlude()
                                        .w(px(menu::PANEL_W))
                                        .py_1()
                                        .rounded(px(8.0))
                                        .bg(rgb(th().on_accent))
                                        .border_1()
                                        .border_color(rgb(th().status_sep))
                                        .shadow_lg()
                                        .line_height(px(20.0))
                                        .flex()
                                        .flex_col()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        });
                                    for (j, ch) in children.iter().enumerate() {
                                        if ch.sep_before {
                                            sub_panel = sub_panel.child(
                                                div().h(px(1.0)).my_1().bg(rgb(th().status_sep)),
                                            );
                                        }
                                        let mut r = div()
                                            .id(format!("md-submenu-item-{j}"))
                                            .px_3()
                                            .h(px(30.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(th().text))
                                            .hover(|s| s.bg(rgb(th().code_bg)))
                                            .child(ch.label().to_string());
                                        if !ch.shortcut.is_empty() {
                                            r = r.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(th().muted))
                                                    .child(ch.shortcut.to_string()),
                                            );
                                        }
                                        let act = ch.action;
                                        sub_panel = sub_panel.child(r.on_click(cx.listener(
                                            move |this, _: &gpui::ClickEvent, window, cx| {
                                                this.run_menu(act, window, cx);
                                            },
                                        )));
                                    }
                                    irow = irow.child(
                                        div()
                                            .absolute()
                                            .top(px(-8.0))
                                            .left(px(menu::PANEL_W - 8.0))
                                            .child(sub_panel),
                                    );
                                }
                                group_panel = group_panel.child(irow);
                                continue;
                            }
                            if !shortcut.is_empty() {
                                irow = irow.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(shortcut.to_string()),
                                );
                            }
                            let act = it.action().expect("普通菜单行一定有动作");
                            group_panel = group_panel.child(irow.on_click(cx.listener(
                                move |this, _: &gpui::ClickEvent, window, cx| {
                                    this.run_menu(act, window, cx);
                                },
                            )));
                        }
                        row = row.child(
                            div()
                                .absolute()
                                .top(px(-8.0))
                                .left(px(menu::PANEL_W - 8.0))
                                .child(group_panel),
                        );
                    }
                    panel = panel.child(row);
                }
                div()
                    .absolute()
                    .top(px(window_chrome::TITLEBAR_H))
                    .left(px(menu::PANEL_LEFT))
                    .child(panel)
            } else {
                div()
            })
            // 标题栏主题下拉：跟随系统 / 明色 / 暗色，当前项打勾
            .child(theme_menu_overlay(self.theme_menu, f32_w, cx))
            // 正文右键菜单
            .child(match self.ctx_menu.clone() {
                Some(m) => {
                    // 子菜单要落进窗口：右侧放得下就贴右，否则翻到左侧；底部不够就往上收
                    const ROW_H: f32 = 30.0;
                    const SEP_H: f32 = 9.0;
                    const GAP: f32 = 8.0;
                    let win_w = f32::from(window.viewport_size().width);
                    let win_h = f32::from(window.viewport_size().height);
                    let mut panel = div()
                        .id("md-ctx-menu")
                        .occlude()
                        .absolute()
                        .left(px(m.x))
                        .top(px(m.y))
                        .w(px(menu::PANEL_W))
                        .py_1()
                        .rounded(px(8.0))
                        .bg(rgb(th().on_accent))
                        .border_1()
                        .border_color(rgb(th().status_sep))
                        .shadow_lg()
                        .line_height(px(20.0))
                        .flex()
                        .flex_col()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                    let mut top = m.y + 4.0;
                    for (i, it) in m.rows.iter().enumerate() {
                        if it.sep_before() {
                            top += SEP_H;
                            panel = panel.child(div().h(px(1.0)).my_1().bg(rgb(th().status_sep)));
                        }
                        let row_top = top;
                        top += ROW_H;
                        let mut row = div()
                            .id(format!("md-ctx-item-{i}"))
                            .px_3()
                            .h(px(30.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .cursor_pointer()
                            .text_sm()
                            .text_color(rgb(th().text))
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(i18n::t(it.key()).to_string());
                        match it.children() {
                            None => {
                                let CtxRow::Item(item) = it else {
                                    unreachable!()
                                };
                                let action = item.action;
                                panel = panel.child(row.on_click(cx.listener(
                                    move |this, _: &gpui::ClickEvent, window, cx| {
                                        this.run_ctx(action, window, cx);
                                    },
                                )));
                                continue;
                            }
                            Some(children) => {
                                let open = m.sub_open == Some(i);
                                row = row.child(
                                    div().text_xs().text_color(rgb(th().muted)).child(if open {
                                        "▾"
                                    } else {
                                        "▸"
                                    }),
                                );
                                row = row
                                    .on_hover(cx.listener(
                                        move |this, hovered: &bool, _window, cx| {
                                            if *hovered {
                                                if let Some(m) = this.ctx_menu.as_mut() {
                                                    if m.sub_open != Some(i) {
                                                        m.sub_open = Some(i);
                                                        cx.notify();
                                                    }
                                                }
                                            }
                                        },
                                    ))
                                    .on_click(cx.listener(
                                        move |this, _: &gpui::ClickEvent, _window, cx| {
                                            if let Some(m) = this.ctx_menu.as_mut() {
                                                m.sub_open = if m.sub_open == Some(i) {
                                                    None
                                                } else {
                                                    Some(i)
                                                };
                                            }
                                            cx.notify();
                                        },
                                    ));
                                if open {
                                    let mut sub_panel = div()
                                        .id("md-ctx-sub-panel")
                                        .occlude()
                                        .w(px(menu::PANEL_W))
                                        .py_1()
                                        .rounded(px(8.0))
                                        .bg(rgb(th().on_accent))
                                        .border_1()
                                        .border_color(rgb(th().status_sep))
                                        .shadow_lg()
                                        .line_height(px(20.0))
                                        .flex()
                                        .flex_col()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        });
                                    for (j, ch) in children.iter().enumerate() {
                                        if ch.sep_before {
                                            sub_panel = sub_panel.child(
                                                div().h(px(1.0)).my_1().bg(rgb(th().status_sep)),
                                            );
                                        }
                                        let action = ch.action;
                                        sub_panel = sub_panel.child(
                                            div()
                                                .id(format!("md-ctx-sub-item-{i}-{j}"))
                                                .px_3()
                                                .h(px(30.0))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_sm()
                                                .text_color(rgb(th().text))
                                                .hover(|s| s.bg(rgb(th().code_bg)))
                                                .child(i18n::t(ch.key).to_string())
                                                .on_click(cx.listener(
                                                    move |this,
                                                          _: &gpui::ClickEvent,
                                                          window,
                                                          cx| {
                                                        this.run_ctx(action, window, cx);
                                                    },
                                                )),
                                        );
                                    }
                                    let sub_h = 8.0
                                        + children
                                            .iter()
                                            .map(|c| ROW_H + if c.sep_before { SEP_H } else { 0.0 })
                                            .sum::<f32>();
                                    let row_left = m.x;
                                    let sub_left = if row_left + menu::PANEL_W - GAP + menu::PANEL_W
                                        <= win_w - 4.0
                                    {
                                        menu::PANEL_W - GAP
                                    } else if row_left >= menu::PANEL_W - 4.0 {
                                        GAP - menu::PANEL_W
                                    } else {
                                        menu::PANEL_W - GAP
                                    };
                                    let sub_top = if row_top - GAP + sub_h <= win_h - 4.0 {
                                        -GAP
                                    } else {
                                        (win_h - 4.0 - sub_h - row_top).max(4.0 - row_top)
                                    };
                                    row = row.child(
                                        div()
                                            .absolute()
                                            .top(px(sub_top))
                                            .left(px(sub_left))
                                            .child(sub_panel),
                                    );
                                }
                                panel = panel.child(row);
                            }
                        }
                    }
                    panel.into_any_element()
                }
                None => div().into_any_element(),
            })
            // 设置（标题栏 `⚙` / `Ctrl+,`）是**独立窗口**，不在主窗里挂浮层，见 `settings.rs`
            // 快速打开（Ctrl+P）：输入过滤，↑↓ 选，Enter 或点行打开
            .child(
                if self.palette.open && !self.show_recent && !self.pending_close {
                    let mut panel = div()
                        .w(px(620.0))
                        .p_3()
                        .rounded(px(10.0))
                        .bg(rgb(th().on_accent))
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(th().muted))
                                        .child("快速打开"),
                                )
                                .child(
                                    div()
                                        .text_base()
                                        .text_color(if self.palette.query.is_empty() {
                                            rgb(th().muted)
                                        } else {
                                            rgb(th().text)
                                        })
                                        .child(if self.palette.query.is_empty() {
                                            "输入文件名 / 标题 / 正文".to_string()
                                        } else {
                                            format!("{}▏", self.palette.query)
                                        }),
                                ),
                        );
                    let rows = self.palette.rows();
                    if rows.is_empty() {
                        panel =
                            panel.child(div().py_2().text_sm().text_color(rgb(th().muted)).child(
                                if self.path.is_none() {
                                    "当前文档还没保存，先 Ctrl+S 再按 Ctrl+P"
                                } else {
                                    "没有匹配的文件"
                                },
                            ));
                    }
                    for (i, (name, dir, snip, sel)) in rows.into_iter().enumerate() {
                        let target = self.palette.path_at(i);
                        let mut row = div()
                            .id(format!("md-palette-{i}"))
                            .flex()
                            .flex_col()
                            .px_2()
                            .py_1()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .child(div().text_base().text_color(rgb(th().text)).child(name))
                                    .child(div().text_xs().text_color(rgb(th().muted)).child(dir)),
                            );
                        if !snip.is_empty() {
                            row =
                                row.child(div().text_xs().text_color(rgb(th().muted)).child(snip));
                        }
                        if sel {
                            row = row.bg(rgb(th().code_bg));
                        }
                        if target.is_some() {
                            row = row.on_click(cx.listener(
                                move |this, _: &gpui::ClickEvent, window, cx| {
                                    this.palette.cur = i;
                                    if let Some(p) = this.palette.cur_path() {
                                        this.palette.close();
                                        this.open_path(&p, window, cx);
                                    }
                                },
                            ));
                        }
                        panel = panel.child(row);
                    }
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgba(th().mask))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                                this.palette.close();
                                cx.notify();
                            }),
                        )
                        .child(panel)
                } else {
                    div()
                },
            )
            // 命令面板（Ctrl+Shift+P）：keymap 全表一行一个动作，输入即筛，回车执行
            .child(if self.cmd.open && !self.pending_close {
                let panel = div()
                    .w(px(620.0))
                    .p_3()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(div().text_sm().text_color(rgb(th().muted)).child("命令"))
                            .child(div().text_base().text_color(rgb(th().text)).child(
                                if self.cmd.query.is_empty() {
                                    "输入命令名 / 快捷键".to_string()
                                } else {
                                    format!("{}▏", self.cmd.query)
                                },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child("↑↓ 选择 · Enter 执行 · Esc 关闭"),
                            ),
                    );
                // 列表限高滚动：BINDS 有几十行，不限高会把标题顶出窗口
                let mut list = div()
                    .id("md-cmd-list")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_h_0()
                    .max_h(px(440.0))
                    .overflow_y_scroll();
                let hits = self.cmd.hits();
                if hits.is_empty() {
                    list = list.child(
                        div()
                            .py_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child("没有匹配的命令"),
                    );
                }
                for (id, (label, group, keys, sel)) in hits.into_iter().zip(self.cmd.rows()) {
                    let mut row = div()
                        .id(format!("md-cmd-{id}"))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(th().code_bg)))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(div().text_base().text_color(rgb(th().text)).child(label))
                                .child(div().text_xs().text_color(rgb(th().muted)).child(group)),
                        )
                        .child(div().text_xs().text_color(rgb(th().muted)).child(keys));
                    if sel {
                        row = row.bg(rgb(th().code_bg));
                    }
                    list = list.child(row.on_click(cx.listener(
                        move |this, _: &gpui::ClickEvent, window, cx| {
                            this.run_command(id, window, cx);
                        },
                    )));
                }
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.cmd.close();
                            cx.notify();
                        }),
                    )
                    .child(panel.child(list))
            } else {
                div()
            })
            // 反链面板（Ctrl+Shift+I）：列出引用本文的每一处，↑↓ 选、Enter 打开
            .child(if self.palette.backlinks_open && !self.pending_close {
                let mut panel = div()
                    .w(px(620.0))
                    .p_3()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(div().text_sm().text_color(rgb(th().muted)).child("反链"))
                            .child(
                                div()
                                    .text_base()
                                    .text_color(rgb(th().text))
                                    .child(format!("{} 处引用", self.palette.backlinks.len())),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child("Ctrl+Shift+I 或 Esc 关闭"),
                            ),
                    );
                let rows = self.palette.backlink_rows();
                if rows.is_empty() {
                    panel = panel.child(
                        div()
                            .py_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child("没有其他笔记引用本文"),
                    );
                }
                for (i, (name, where_, snip, sel)) in rows.into_iter().enumerate() {
                    let mut row = div()
                        .id(format!("md-backlink-{i}"))
                        .flex()
                        .flex_col()
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(th().code_bg)))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(
                                    div()
                                        .text_base()
                                        .text_color(rgb(th().wiki_link))
                                        .child(name),
                                )
                                .child(div().text_xs().text_color(rgb(th().muted)).child(where_)),
                        )
                        .child(div().text_xs().text_color(rgb(th().muted)).child(snip));
                    if sel {
                        row = row.bg(rgb(th().code_bg));
                    }
                    row =
                        row.on_click(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                            this.palette.backlink_cur = i;
                            this.open_backlink(window, cx);
                        }));
                    panel = panel.child(row);
                }
                // 未链接的提及：同一个列表样式，点了直接开那份文件
                let mentions = self.palette.mentions.clone();
                if !mentions.is_empty() {
                    panel = panel.child(
                        div()
                            .pt_2()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(div().text_sm().text_color(rgb(th().muted)).child("未链接"))
                            .child(
                                div()
                                    .text_base()
                                    .text_color(rgb(th().text))
                                    .child(format!("{} 处提及", mentions.len())),
                            ),
                    );
                    for (i, (path, line, snip)) in mentions.into_iter().enumerate() {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        panel = panel.child(
                            div()
                                .id(format!("md-mention-{i}"))
                                .flex()
                                .flex_col()
                                .px_2()
                                .py_1()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(th().code_bg)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_base()
                                                .text_color(rgb(th().muted))
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(th().muted))
                                                .child(format!("第 {} 行", line + 1)),
                                        ),
                                )
                                .child(div().text_xs().text_color(rgb(th().muted)).child(snip))
                                .on_click(cx.listener(
                                    move |this, _: &gpui::ClickEvent, window, cx| {
                                        let p = this.palette.mentions.get(i).map(|m| m.0.clone());
                                        if let Some(target) = p {
                                            this.palette.backlinks_open = false;
                                            this.open_path(&target, window, cx);
                                        }
                                    },
                                )),
                        );
                    }
                }
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.palette.backlinks_open = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 查找 / 替换浮层（Ctrl+F / Ctrl+H）：贴在右上角的常驻小面板，
            // 输入即找，Enter 下一个，Shift+Enter 上一个，Esc 关闭。
            // 不加遮罩——照着面板改正文是常见动作，遮住就干不了了。
            .child(if self.search_open && !self.pending_close {
                let n = self.search_hits.len();
                let hits = if self.projfind.project {
                    self.projfind.summary()
                } else if n == 0 {
                    "0/0".to_string()
                } else {
                    format!("{}/{}", self.search_cur + 1, n)
                };
                let tab_hint = if self.projfind.project {
                    "↑↓ 选行 · Enter 勾/取消 · Ctrl+Enter 替换选中的 · Esc 关闭"
                } else if self.replace_open {
                    "Tab 切换 · Ctrl+Enter 全部替换 · Esc 关闭"
                } else {
                    "Ctrl+H 替换 · Esc 关闭"
                };
                let mut panel = div()
                    .absolute()
                    .top(px(52.0))
                    .right(px(24.0))
                    .w(px(if self.projfind.project { 620.0 } else { 440.0 }))
                    .p_2()
                    .rounded(px(8.0))
                    .bg(rgb(th().on_accent))
                    .border_1()
                    .border_color(rgb(th().status_sep))
                    .shadow_lg()
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap_1()
                    // 查找行
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(div().text_xs().text_color(rgb(th().muted)).child("查找"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_base()
                                    .text_color(rgb(if self.search_query.is_empty() {
                                        th().muted
                                    } else {
                                        th().text
                                    }))
                                    .child(if self.search_query.is_empty() {
                                        "输入要查找的内容".to_string()
                                    } else if self.replace_open && self.replace_focus == 0 {
                                        format!("{}▏", self.search_query)
                                    } else {
                                        self.search_query.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(if n == 0 { th().muted } else { th().accent }))
                                    .child(hits),
                            )
                            // 作用范围开关：当前文档 ↔ 整个项目（换的只是命中从哪来）
                            .child(
                                div()
                                    .id("md-replace-scope")
                                    .occlude()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(if self.projfind.project {
                                        th().accent
                                    } else {
                                        th().code_bg
                                    }))
                                    .hover(|s| s.bg(rgb(th().status_sep)))
                                    .text_xs()
                                    .text_color(rgb(if self.projfind.project {
                                        th().on_accent
                                    } else {
                                        th().muted
                                    }))
                                    .child(if self.projfind.project {
                                        "整个项目"
                                    } else {
                                        "当前文档"
                                    })
                                    .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        this.toggle_replace_scope(cx);
                                    })),
                            )
                            .when(!self.projfind.project, |d| {
                                d.child(
                                    div()
                                        .id("md-find-case")
                                        .occlude()
                                        .px_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(rgb(if self.search_case {
                                            th().accent
                                        } else {
                                            th().code_bg
                                        }))
                                        .hover(|s| s.bg(rgb(th().status_sep)))
                                        .text_xs()
                                        .text_color(rgb(if self.search_case {
                                            th().on_accent
                                        } else {
                                            th().muted
                                        }))
                                        .child("Aa")
                                        .on_click(cx.listener(
                                            |this, _: &gpui::ClickEvent, _, cx| {
                                                this.toggle_search_case(cx);
                                            },
                                        )),
                                )
                                .child(
                                    div()
                                        .id("md-find-word")
                                        .occlude()
                                        .px_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(rgb(if self.search_whole_word {
                                            th().accent
                                        } else {
                                            th().code_bg
                                        }))
                                        .hover(|s| s.bg(rgb(th().status_sep)))
                                        .text_xs()
                                        .text_color(rgb(if self.search_whole_word {
                                            th().on_accent
                                        } else {
                                            th().muted
                                        }))
                                        .child("词")
                                        .on_click(cx.listener(
                                            |this, _: &gpui::ClickEvent, _, cx| {
                                                this.toggle_search_whole_word(cx);
                                            },
                                        )),
                                )
                                .child(
                                    div()
                                        .id("md-find-re")
                                        .occlude()
                                        .px_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(rgb(if self.search_regex {
                                            th().accent
                                        } else {
                                            th().code_bg
                                        }))
                                        .hover(|s| s.bg(rgb(th().status_sep)))
                                        .text_xs()
                                        .text_color(rgb(if self.search_regex {
                                            th().on_accent
                                        } else {
                                            th().muted
                                        }))
                                        .child(".*")
                                        .on_click(cx.listener(
                                            |this, _: &gpui::ClickEvent, _, cx| {
                                                this.toggle_search_regex(cx);
                                            },
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .id("md-find-prev")
                                    .occlude()
                                    .px_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(th().code_bg)))
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child("↑")
                                    .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        this.find_prev();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("md-find-next")
                                    .occlude()
                                    .px_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(th().code_bg)))
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child("↓")
                                    .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        this.find_next();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("md-find-close")
                                    .occlude()
                                    .px_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(th().code_bg)))
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child("×")
                                    .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        this.close_find();
                                        cx.notify();
                                    })),
                            ),
                    );
                if self.replace_open {
                    panel = panel.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(div().text_xs().text_color(rgb(th().muted)).child("替换"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_base()
                                    .text_color(rgb(if self.replace_with.is_empty() {
                                        th().muted
                                    } else {
                                        th().text
                                    }))
                                    .child(if self.replace_with.is_empty() {
                                        if self.replace_focus == 1 {
                                            "输入替换为… ▏".to_string()
                                        } else {
                                            "输入替换为…".to_string()
                                        }
                                    } else if self.replace_focus == 1 {
                                        format!("{}▏", self.replace_with)
                                    } else {
                                        self.replace_with.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .id("md-replace-one")
                                    .occlude()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(th().code_bg))
                                    .hover(|s| s.bg(rgb(th().status_sep)))
                                    .text_xs()
                                    .text_color(rgb(th().text))
                                    .child("替换")
                                    .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        this.replace_current();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("md-replace-all")
                                    .occlude()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(th().code_bg))
                                    .hover(|s| s.bg(rgb(th().status_sep)))
                                    .text_xs()
                                    .text_color(rgb(th().text))
                                    .child(if self.projfind.project {
                                        format!(
                                            "替换 {} 篇 {} 处",
                                            self.projfind.picked_files(),
                                            self.projfind.picked()
                                        )
                                    } else {
                                        "全部".to_string()
                                    })
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, window, cx| {
                                            this.replace_all(&ReplaceAll, window, cx);
                                            cx.notify();
                                        },
                                    )),
                            ),
                    );
                }
                // 项目范围的结果列表：文件行（整篇全勾/全不勾）+ 命中行（单处勾选）
                if self.projfind.project {
                    let mut list = div().flex().flex_col().gap_1().pt_1();
                    let start = self.projfind.scroll();
                    for (i, row) in self.projfind.rows().iter().enumerate() {
                        let idx = start + i;
                        let selected = idx == self.projfind.cur;
                        match row {
                            projfind::Row::File {
                                name,
                                dir,
                                count,
                                picked,
                                ..
                            } => {
                                let all_on = picked == count;
                                list = list.child(
                                    div()
                                        .id(("md-proj-file", idx))
                                        .occlude()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .px_1()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(rgb(if selected {
                                            th().code_bg
                                        } else {
                                            th().on_accent
                                        }))
                                        .on_click(cx.listener(
                                            move |this, _: &gpui::ClickEvent, _, cx| {
                                                this.projfind.click(idx);
                                                cx.notify();
                                            },
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(if all_on {
                                                    th().accent
                                                } else {
                                                    th().muted
                                                }))
                                                .child(if all_on { "☑" } else { "☐" }),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(rgb(th().text))
                                                .child(name.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .text_color(rgb(th().muted))
                                                .child(dir.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(th().muted))
                                                .child(format!("{picked}/{count}")),
                                        ),
                                );
                            }
                            projfind::Row::Hit {
                                line, preview, on, ..
                            } => {
                                list = list.child(
                                    div()
                                        .id(("md-proj-hit", idx))
                                        .occlude()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .pl(px(18.0))
                                        .pr_1()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(rgb(if selected {
                                            th().code_bg
                                        } else {
                                            th().on_accent
                                        }))
                                        .on_click(cx.listener(
                                            move |this, _: &gpui::ClickEvent, _, cx| {
                                                this.projfind.click(idx);
                                                cx.notify();
                                            },
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(if *on {
                                                    th().accent
                                                } else {
                                                    th().muted
                                                }))
                                                .child(if *on { "☑" } else { "☐" }),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(th().muted))
                                                .child(format!("{line}")),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .text_color(rgb(if *on {
                                                    th().text
                                                } else {
                                                    th().muted
                                                }))
                                                .child(preview.clone()),
                                        ),
                                );
                            }
                        }
                    }
                    panel = panel.child(list);
                }
                let footer = if self.projfind.project {
                    format!("↑↓ 选行 · Enter 勾选 · {tab_hint}")
                } else {
                    format!("Enter 下一个 · {tab_hint}")
                };
                panel.child(div().text_xs().text_color(rgb(th().muted)).child(footer))
            } else {
                div()
            })
    }
}

/// 标题栏主题按钮的图标：跟随系统 ◐ / 明色 ☀ / 暗色 ☾
fn theme_glyph() -> &'static str {
    match theme::mode() {
        theme::ThemeMode::System => "◐",
        theme::ThemeMode::Light => "☀",
        theme::ThemeMode::Dark => "☾",
    }
}

/// 标题栏「主题样式」下拉：跟随系统 / 明色 / 暗色，当前项打勾。
/// 位置按「窗口右端 − 窗口按钮 − 设置按钮」算，右对齐到主题按钮。
fn theme_menu_overlay(open: bool, f32_w: f32, cx: &mut Context<MarkDocs>) -> AnyElement {
    if !open {
        return div().into_any_element();
    }
    const W: f32 = 156.0;
    let now = theme::mode();
    let mut items: Vec<AnyElement> = Vec::with_capacity(3);
    for m in [
        theme::ThemeMode::System,
        theme::ThemeMode::Light,
        theme::ThemeMode::Dark,
    ] {
        let active = now == m;
        items.push(
            div()
                .id(format!("md-theme-{}", m.as_str()))
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .h(px(30.0))
                .text_sm()
                .text_color(rgb(if active { th().accent } else { th().text }))
                .when(active, |s| s.bg(rgb(th().code_bg)))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(th().code_bg)))
                .child(match m {
                    theme::ThemeMode::System => i18n::t("set.system"),
                    theme::ThemeMode::Light => i18n::t("set.light"),
                    theme::ThemeMode::Dark => i18n::t("set.dark"),
                })
                .child(if active { "✓" } else { "" })
                .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                    this.theme_menu = false;
                    this.set_theme_mode(m, cx);
                }))
                .into_any_element(),
        );
    }

    let right_edge = window_chrome::BUTTONS_W + window_chrome::ICON_BTN_W;
    let left = (f32_w - right_edge - W).max(4.0);
    div()
        .absolute()
        .top(px(window_chrome::TITLEBAR_H))
        .left(px(left))
        .w(px(W))
        .py_1()
        .rounded(px(8.0))
        .bg(rgb(th().on_accent))
        .border_1()
        .border_color(rgb(th().status_sep))
        .shadow_lg()
        .line_height(px(20.0))
        .flex()
        .flex_col()
        .occlude()
        .children(items)
        .into_any_element()
}
