//! `impl Render for MarkDocs`：整个窗口的组件树。
//!
//! 只是「把状态摆成 UI」，不放业务逻辑；正文交给 `DocElement`（见 `draw.rs`）。

use gpui::{IntoElement, Render, Window, div, px};

use crate::draw::*;
use crate::*;
impl Render for MarkDocs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 标题栏宽度钉死成「窗口可视宽度」：`w_full()` 会跟着父容器被正文撑宽
        // （章节按 760 版心排版，窗口一窄父容器就先溢出），右侧的窗口按钮会被推到可视区外。
        // gpui 0.3.0 的 `viewport_size()` 报的已经是**逻辑像素**（和布局同一套坐标），
        // 不要再除缩放比，否则 200% 屏上算出来的宽度只有一半，品牌区会被误判成「窄窗口」。
        let bar_w = px(f32::from(window.viewport_size().width));
        // 空间不够时先让品牌名（纯装饰）让位，把宽度留给标签：
        // 品牌 132 + 菜单 208 + 按钮 120 之后，标签区不足 300 就把品牌收起来。
        let menus_w = menu::BUTTON_W * menu::MENUS.len() as f32;
        let right_w = window_chrome::BUTTONS_W
            + window_chrome::ICON_BTN_W * 2.0
            + if self.project_title.is_empty() {
                0.0
            } else {
                150.0
            };
        let f32_w = f32::from(bar_w);
        let brand = f32_w - menu::TITLE_W - menus_w - right_w >= 300.0;
        let narrow = !brand;
        // 脏内容节流写草稿（同一版本不写、两版间隔 ≥3 秒），崩溃后能恢复
        self.maybe_write_draft();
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
        // 光标落在链接里时，状态栏直接报出目标地址（地址不在正文里，只能这样看到）
        let link_hint = self
            .editor
            .doc
            .blocks
            .get(self.editor.caret.block)
            .and_then(|b| {
                b.links
                    .iter()
                    .find(|l| self.editor.caret.byte >= l.start && self.editor.caret.byte <= l.end)
                    .map(|l| {
                        if matches!(l.kind, markdocs_core::model::LinkKind::Wiki) {
                            return format!("双链 → {}（Ctrl+点击跳转）", l.href);
                        }
                        // 长地址截一下，状态栏不该被一条 URL 撑满
                        let mut h: String = l.href.chars().take(52).collect();
                        if h.len() < l.href.len() {
                            h.push('…');
                        }
                        format!("链接 → {h}")
                    })
            });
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
        } else if self.is_dirty() {
            "● 未保存 · Ctrl+S 保存".to_string()
        } else if let Some(h) = link_hint {
            h
        } else {
            self.status
                .clone()
                .unwrap_or_else(|| "Ctrl+S 保存".to_string())
        };
        let status_color = if self.search_open || self.replace_open {
            rgb(th().accent)
        } else if self.is_dirty() {
            rgb(th().dirty)
        } else {
            rgb(th().muted)
        };
        // 项目总字数：最多每 3 秒重算一次，不拖输入路径
        let project_words = if let Some(root) = self.project_root.clone() {
            let stale = self
                .project_words_at
                .map(|t| t.elapsed().as_secs() >= 3)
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
            // 从资源管理器把 .md 拖进窗口就打开它。拖拽回调只给 `&mut App`，
            // 所以先攒一个 Entity 句柄，靠 `update` 回到视图里改状态。
            .on_drop::<gpui::ExternalPaths>(move |paths, window, cx| {
                if let Some(p) = paths.paths().first().cloned() {
                    this_entity.update(cx, |v, cx| v.open_path(&p, window, cx));
                }
            })
            .text_size(px(fs()))
            .line_height(px(fs() * theme::line_ratio()))
            .font_family("Microsoft YaHei")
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
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::find_prev_action))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::replace_all))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::line_start))
            .on_action(cx.listener(Self::line_end))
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
            .on_action(cx.listener(Self::toggle_nav))
            .on_action(cx.listener(Self::toggle_export_panel))
            .on_action(cx.listener(Self::toggle_backlinks))
            .on_action(cx.listener(Self::open_rename))
            .on_action(cx.listener(Self::toggle_source))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(|this, e: &gpui::ScrollEvent, _w, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(20.0)).y) as f64;
                this.scroll_by(-dy, cx);
            }))
            // 整行就是拖拽区（`HTCAPTION`）：菜单、按钮、项目名各自有 hitbox，会盖住它。
            .child(
                window_chrome::make_draggable(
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
                    // 左侧一组：品牌 + 四组菜单（固定宽，不参与分配）
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_none()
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
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(th().accent))
                                    .child("MarkDocs"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child(env!("CARGO_PKG_VERSION")),
                            ),
                                )
                            })
                    .children(menu::MENUS.iter().enumerate().map(|(i, mid)| {
                        let mid = *mid;
                        let label = mid.name();
                        let active = self.open_menu == Some(mid);
                        div()
                            .id(format!("md-menu-{i}"))
                            .occlude()
                            .w(px(menu::BUTTON_W))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_sm()
                            .bg(rgb(if active {
                                th().code_bg
                            } else {
                                th().outline_bg
                            }))
                            .text_color(rgb(if active { th().accent } else { th().text }))
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(label)
                            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                                this.open_menu = if this.open_menu == Some(mid) {
                                    None
                                } else {
                                    Some(mid)
                                };
                                cx.notify();
                            }))
                    })),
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
                                    .text_color(rgb(th().muted))
                                    .hover(|s| {
                                        s.bg(rgb(th().code_bg)).text_color(rgb(th().text))
                                    })
                                    .child("◐")
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, _, cx| {
                                            this.flip_theme(cx);
                                        },
                                    )),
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
                                    .text_color(rgb(if self.show_settings {
                                        th().accent
                                    } else {
                                        th().muted
                                    }))
                                    .hover(|s| {
                                        s.bg(rgb(th().code_bg)).text_color(rgb(th().text))
                                    })
                                    .child("⚙")
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, _, cx| {
                                            this.toggle_settings(cx);
                                        },
                                    )),
                            )
                            .when(!self.project_title.is_empty(), |row| {
                                row.child(
                                    div()
                                        .id("md-project-chip")
                                        .max_w(px(140.0))
                                        .px_2()
                                        .py_1()
                                        .mr_2()
                                        .rounded(px(4.0))
                                        .overflow_hidden()
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .hover(|s| s.bg(rgb(th().code_bg)))
                                        .child(format!("项目 · {}", self.project_title))
                                        .on_click(cx.listener(
                                            |this, _: &gpui::ClickEvent, window, cx| {
                                                this.toggle_nav(&ToggleNav, window, cx);
                                            },
                                        )),
                                )
                            })
                            .child(window_chrome::window_buttons(
                                *th(),
                                window_chrome::is_maximized(window),
                            )),
                    )
                ),
            )
            // 标签条：独立一行。标题栏只留品牌 / 菜单 / 主题 / 设置 / 窗口按钮
            .child({
                const TAB_H: f32 = 34.0;
                let entries = self.tab_entries();
                let n = entries.len().max(1) as f32;
                // 每个标签等宽：宽了封顶 220，挤了往 40 压；末尾给「＋」留一格
                let avail = (f32_w - 40.0).max(160.0);
                let tab_w = (avail / n).clamp(40.0, 220.0);
                let mut strip = div()
                    .id("md-tabstrip")
                    .w(bar_w)
                    .h(px(TAB_H))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .px_1()
                    .bg(rgb(th().outline_bg))
                    .border_b_1()
                    .border_color(rgb(th().status_sep))
                    .overflow_hidden()
                    // 滚轮（上下或左右都算）在标签之间循环切换
                    .on_scroll(cx.listener(
                        |this, e: &gpui::ScrollEvent, _w, cx| {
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
                        },
                    ));
                        for (i, (name, dirty)) in entries.into_iter().enumerate() {
                            let active = i == self.active_tab;
                            strip = strip.child(
                                div()
                                    .id(format!("md-tab-{i}"))
                                    .occlude()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .h_full()
                                    .flex_none()
                                    // Chrome 一样的宽度区间：太窄看不见名字，太宽挤掉别人
                                    .w(px(tab_w))
                                    .px_2()
                                    .cursor_pointer()
                                    .border_r_1()
                                    .border_color(rgb(th().status_sep))
                                    .bg(rgb(if active { th().page } else { th().outline_bg }))
                                    .border_t_2()
                                    .border_color(rgb(if active {
                                        th().accent
                                    } else {
                                        th().status_sep
                                    }))
                                    .child(div().text_xs().text_color(rgb(th().dirty)).child(
                                        if dirty { "●" } else { "" },
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_sm()
                                            .text_color(rgb(if active {
                                                th().text
                                            } else {
                                                th().outline_text
                                            }))
                                            .child(name.clone()),
                                    )
                                    // 每个标签自带 ×：只关这一格
                                    .child(
                                        div()
                                            .id(format!("md-tab-x-{i}"))
                                            .occlude()
                                            .px_1()
                                            .rounded_md()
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
                                    .on_drop(cx.listener(
                                        move |this, d: &TabDrag, _window, cx| {
                                            this.move_tab(d.from, i, cx);
                                        },
                                    ))
                                    .on_click(cx.listener(
                                        move |this, _: &gpui::ClickEvent, _, cx| {
                                            this.switch_tab(i);
                                            cx.notify();
                                        },
                                    ))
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
                strip = strip.child(
                    div()
                        .id("md-tab-new")
                        .occlude()
                        .w(px(28.0))
                        .h(px(TAB_H - 8.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .rounded(px(4.0))
                        .text_sm()
                        .text_color(rgb(th().muted))
                        .hover(|s| s.bg(rgb(th().code_bg)).text_color(rgb(th().text)))
                        .child("+")
                        .on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| {
                            this.new_tab(window, cx);
                        })),
                );
                strip
            })
            // 主体是左右分栏：左项目导航（有 project.md 才出现，可折叠）+ 右编辑区
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(if self.nav_visible() {
                        let cur = self.path.clone();
                        let mut col = div()
                            .w(px(nav::NAV_W))
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(rgb(th().outline_bg))
                            .border_r_1()
                            .border_color(rgb(th().status_sep))
                            .overflow_hidden()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .border_b_1()
                                    .border_color(rgb(th().status_sep))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(th().text))
                                            .child("项目"),
                                    )
                                    .child(
                                        div()
                                            .id("md-nav-collapse")
                                            .px_1()
                                            .rounded(px(4.0))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(rgb(th().muted))
                                            .hover(|s| s.bg(rgb(th().code_bg)))
                                            .child("收起")
                                            .on_click(cx.listener(
                                                |this, _: &gpui::ClickEvent, _, cx| {
                                                    this.nav_open = false;
                                                    cx.notify();
                                                },
                                            )),
                                    ),
                            );
                        for (i, e) in self.nav_nodes.iter().enumerate() {
                            let active =
                                !e.is_dir && cur.as_deref() == Some(e.path.as_path());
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
                                .child(if e.is_dir {
                                    format!("▸ {}", e.name)
                                } else {
                                    e.name.clone()
                                });
                            if e.is_dir {
                                col = col.child(row);
                            } else {
                                let p = e.path.clone();
                                col = col.child(row.cursor_pointer().hover(|s| {
                                    s.bg(rgb(th().code_bg))
                                }).on_click(cx.listener(
                                    move |this, _: &gpui::ClickEvent, window, cx| {
                                        this.open_path(&p, window, cx);
                                    },
                                )));
                            }
                        }
                        if self.nav_nodes.is_empty() {
                            col = col.child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child("项目里还没有 Markdown 文件"),
                            );
                        }
                        col
                    } else {
                        div()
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
                    .child(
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
                            ),
                    ),
            )
        )
        )
            // 顶部菜单下拉：对齐对应菜单按钮，点条目执行，点正文收起
            .child(if let Some(id) = self.open_menu {
                let idx = menu::MENUS.iter().position(|m| *m == id).unwrap_or(0);
                let items = menu::items(id);
                let mut panel = div()
                    .id("md-menu-panel")
                    .occlude()
                    .w(px(248.0))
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
                for (i, it) in items.iter().enumerate() {
                    if it.sep_before() {
                        panel = panel.child(div().h(px(1.0)).my_1().bg(rgb(th().status_sep)));
                    }
                    let label = it.label();
                    let shortcut = it.shortcut();
                    let mut row = div()
                        .id(format!("md-menu-item-{i}"))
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
                        .child(div().flex().flex_row().items_center().gap_1().child(label.to_string()));
                    if let Some(children) = it.children() {
                        // 子菜单行：右侧一个 ▸，点击展开/收起，鼠标移上去也展开
                        let open_here = self.open_submenu == Some(i);
                        if open_here {
                            row = row.bg(rgb(th().code_bg));
                        }
                        row = row
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child(if open_here { "▾" } else { "▸" }),
                            )
                            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                                if *hovered && this.open_submenu != Some(i) {
                                    this.open_submenu = Some(i);
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                                this.open_submenu = if this.open_submenu == Some(i) {
                                    None
                                } else {
                                    Some(i)
                                };
                                cx.notify();
                            }));
                        if open_here {
                            // 子菜单挂在这一行里用 absolute 贴右上角——
                            // 靠「第几行 × 行高」推算位置会跟真实字体行高对不上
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
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                            for (j, ch) in children.iter().enumerate() {
                                if ch.sep_before {
                                    sub_panel = sub_panel
                                        .child(div().h(px(1.0)).my_1().bg(rgb(th().status_sep)));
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
                            row = row.child(
                                div()
                                    .absolute()
                                    .top(px(-8.0))
                                    .left(px(menu::PANEL_W - 28.0))
                                    .child(sub_panel),
                            );
                        }
                        panel = panel.child(row);
                        continue;
                    }
                    if !shortcut.is_empty() {
                        row = row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(th().muted))
                                .child(shortcut.to_string()),
                        );
                    }
                    let act = it.action().expect("普通菜单行一定有动作");
                    panel = panel.child(row.on_click(cx.listener(
                        move |this, _: &gpui::ClickEvent, window, cx| {
                            this.run_menu(act, window, cx);
                        },
                    )));
                }
                div()
                    .absolute()
                    .top(px(30.0))
                    .left(px(menu::dropdown_left(idx)))
                    .child(panel)
            } else {
                div()
            })
            // 设置浮层（标题栏 `⚙`）：字号 / 行距 / 主题 / 语法标记，改完立刻生效并落 ui.txt
            .child(if self.show_settings && !self.pending_close {
                // 一行放「名称 + 当前值」，右侧跟按钮：浮层有六行了，再拆两行会顶出窗口
                let row = |label: &'static str, hint: String| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .py(px(4.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(div().text_sm().text_color(rgb(th().text)).child(label))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .overflow_hidden()
                                        .child(hint),
                                ),
                        )
                };

                let step_btn = |id: &'static str, glyph: &'static str| {
                    div()
                        .id(id)
                        .w(px(26.0))
                        .h(px(24.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .text_sm()
                        .text_color(rgb(th().text))
                        .bg(rgb(th().code_bg))
                        .hover(|s| s.bg(rgb(th().status_sep)))
                        .child(glyph)
                };

                let mut panel = div()
                    .id("md-settings-panel")
                    // 浮层必须自己挡住下面的正文：gpui 里没有 hitbox 的背景区域
                    // 会把点击透给下层元素（点「行距」会顺手把光标挪进正文）。
                    .occlude()
                    .w(px(380.0))
                    .p_3()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(th().text))
                            .child(i18n::t("set.title")),
                    )
                    // 字号
                    .child(
                        row(i18n::t("set.font"), i18n::fill(i18n::t("set.font_hint"), "size", &format!("{:.0}", fs())))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(step_btn("md-set-font-minus", "A−").on_click(
                                    cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        this.zoom_by(-1.0, cx);
                                    }),
                                ))
                                .child(step_btn("md-set-font-plus", "A+").on_click(
                                    cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        this.zoom_by(1.0, cx);
                                    }),
                                )),
                        ),
                    )
                    // 行距
                    .child(
                        row(i18n::t("set.ratio"), i18n::fill(i18n::t("set.ratio_hint"), "r", &format!("{:.2}", theme::line_ratio()))).child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(step_btn("md-set-ratio-minus", "−").on_click(
                                    cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        let r = theme::line_ratio() - 0.05;
                                        this.set_ratio_pref(r, cx);
                                    }),
                                ))
                                .child(step_btn("md-set-ratio-plus", "+").on_click(
                                    cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                        let r = theme::line_ratio() + 0.05;
                                        this.set_ratio_pref(r, cx);
                                    }),
                                )),
                        ),
                    )
                    // 主题
                    .child(
                        row(i18n::t("set.theme"),
                            if DARK_MODE.load(Ordering::Relaxed) {
                                i18n::t("set.dark").to_string()
                            } else {
                                i18n::t("set.light").to_string()
                            },
                                                    )
                        .child(
                            div()
                                .id("md-set-theme")
                                .px_2()
                                .py_1()
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .text_sm()
                                .text_color(rgb(th().text))
                                .bg(rgb(th().code_bg))
                                .hover(|s| s.bg(rgb(th().status_sep)))
                                .child(i18n::t("set.switch"))
                                .on_click(cx.listener(
                                    |this, _: &gpui::ClickEvent, _, cx| {
                                        this.flip_theme(cx);
                                    },
                                )),
                        ),
                    )
                    // 语法标记
                    .child(
                        row(
                            i18n::t("set.markup"),
                            if theme::markup_always() {
                                i18n::t("set.markup_hint_on").to_string()
                            } else {
                                i18n::t("set.markup_hint_off").to_string()
                            },
                                                    )
                        .child(
                            div()
                                .id("md-set-markup")
                                .px_2()
                                .py_1()
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .text_sm()
                                .text_color(rgb(th().text))
                                .bg(rgb(th().code_bg))
                                .hover(|s| s.bg(rgb(th().status_sep)))
                                .child(if theme::markup_always() { i18n::t("set.off") } else { i18n::t("set.on") })
                                .on_click(cx.listener(
                                    |this, _: &gpui::ClickEvent, _, cx| {
                                        this.toggle_markup_always(cx);
                                    },
                                )),
                        ),
                    );
                // 外置主题：在「内置 + themes 目录里的每个 .jsonc」之间轮换，旁边给个重载
                panel = panel.child(
                    row(
                        i18n::t("set.theme_file"),
                        i18n::fill_vars(
                            i18n::t("set.dir_hint"),
                            &[
                                ("name", &theme_file::active_name().unwrap_or_else(|| i18n::t("set.builtin").to_string())),
                                ("dir", "themes"),
                            ],
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("md-set-theme-next")
                                    .px_2()
                                    .py_1()
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(rgb(th().text))
                                    .bg(rgb(th().code_bg))
                                    .hover(|s| s.bg(rgb(th().status_sep)))
                                    .child(i18n::t("set.next"))
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, _, cx| {
                                            this.cycle_theme(cx);
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("md-set-theme-reload")
                                    .px_2()
                                    .py_1()
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .hover(|s| s.bg(rgb(th().status_sep)))
                                    .child(i18n::t("set.reload"))
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, _, cx| {
                                            this.reload_theme(cx);
                                        },
                                    )),
                            ),
                    ),
                );
                panel = panel.child(
                    row(
                        i18n::t("set.lang"),
                        i18n::fill_vars(i18n::t("set.dir_hint"), &[("name", &i18n::current_name()), ("dir", "langs")]),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("md-set-lang-next")
                                    .px_2()
                                    .py_1()
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(rgb(th().text))
                                    .bg(rgb(th().code_bg))
                                    .hover(|s| s.bg(rgb(th().status_sep)))
                                    .child(i18n::t("set.next"))
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, _, cx| {
                                            this.cycle_lang(cx);
                                        },
                                    )),
                            ),
                    ),
                );
                panel = panel.child(
                    div()
                        .pt_1()
                        .text_xs()
                        .text_color(rgb(th().muted))
                        .child(i18n::t("set.hint")),
                );
                div()
                    .absolute()
                    .top(px(window_chrome::TITLEBAR_H))
                    .right(px(window_chrome::BUTTONS_W + 4.0))
                    .child(panel)
            } else {
                div()
            })
            // 导出面板（Ctrl+Shift+B）：列清各出口与说明，点一行即选路径导出
            .child(if self.export_panel_open && !self.pending_close {
                let rows: [(ExportJob, &str, &str); 6] = [
                    (
                        ExportJob::Html,
                        "HTML（整书）",
                        "单文件、图片内嵌，可直接打开或打印",
                    ),
                    (
                        ExportJob::Pdf,
                        "PDF",
                        "A4 分页，借系统里的 Edge / Chrome 直接转成 PDF",
                    ),
                    (
                        ExportJob::Docx,
                        "Word（.docx）",
                        "标题 / 段落 / 列表 / 表格 / 图片 / 链接",
                    ),
                    (
                        ExportJob::Epub,
                        "EPUB 电子书",
                        "章节顺序、图片打包、包内互链",
                    ),
                    (
                        ExportJob::Site,
                        "静态网站",
                        "index.html + chapters/ + assets/",
                    ),
                    (
                        ExportJob::Publish,
                        "发布成网站…",
                        "生成站点并给出发布入口",
                    ),
                ];
                let scope = if self.project_root.is_some() {
                    format!(
                        "按项目《{}》整书导出；导出物不改写源 .md",
                        self.project_title
                    )
                } else {
                    "当前文档单独导出；导出物不改写源 .md".to_string()
                };
                let mut panel = div()
                    .w(px(560.0))
                    .p_4()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    // 面板内文字压回紧凑行高：窗口逻辑高度可能只有 ~500，六行说明要放得下
                    .line_height(px(22.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_lg()
                            .line_height(px(26.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(th().text))
                            .child("导出"),
                    )
                    .child(
                        div()
                            .pb_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child(scope),
                    );
                for (i, (job, title, desc)) in rows.into_iter().enumerate() {
                    panel = panel.child(
                        div()
                            .id(format!("md-export-{i}"))
                            .px_2()
                            .py_1()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(div().text_sm().text_color(rgb(th().text)).child(title))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child(desc),
                            )
                            .on_click(cx.listener(
                                move |this, _: &gpui::ClickEvent, window, cx| {
                                    this.export_panel_open = false;
                                    this.export_target(job, window, cx);
                                },
                            )),
                    );
                }
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.export_panel_open = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 关于：版本号 + 常用快捷键一览，点空白或「关闭」收起
            .child(if self.about_open && !self.pending_close {
                let shortcuts: [(&str, &str); 16] = [
                    ("保存", "Ctrl+S"),
                    ("另存为", "Ctrl+Shift+S"),
                    ("重命名（含改引用）", "Ctrl+Shift+M"),
                    ("查找", "Ctrl+F"),
                    ("查找替换", "Ctrl+H"),
                    ("快速打开", "Ctrl+P"),
                    ("反向链接", "Ctrl+Shift+I"),
                    ("切换标签", "Ctrl+Tab"),
                    ("新建 / 关闭标签", "Ctrl+N / Ctrl+W"),
                    ("项目导航", "Ctrl+Shift+N"),
                    ("篇内大纲", "Ctrl+Shift+O"),
                    ("导出面板", "Ctrl+Shift+B"),
                    ("导出 HTML", "Ctrl+Shift+E"),
                    ("切换主题", "Ctrl+T"),
                    ("撤销 / 重做", "Ctrl+Z / Ctrl+Shift+Z"),
                    ("字号", "Ctrl+= / Ctrl+- / Ctrl+0"),
                ];
                let mut panel = div()
                    .w(px(560.0))
                    .p_4()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    // 与导出面板同理：紧凑行高，小窗口里 12 条快捷键铺成两列才放得下
                    .line_height(px(20.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_lg()
                            .line_height(px(26.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(th().text))
                            .child(format!("MarkDocs {}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(
                        div()
                            .pb_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child("本地 Markdown 写作与成书导出 · 磁盘 .md 是权威源"),
                    );
                // 两列各 7 条：单列 14 行在 ~500 逻辑高的窗口里会顶出上下边
                let mut grid = div().flex().flex_row().gap_6().pb_1();
                for col in [&shortcuts[..7], &shortcuts[7..]] {
                    let mut c = div().flex().flex_col().flex_1().gap_1();
                    for (label, key) in col {
                        c = c.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(th().text))
                                        .child(*label),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(*key),
                                ),
                        );
                    }
                    grid = grid.child(c);
                }
                panel = panel.child(grid);
                panel = panel.child(
                    div()
                        .pt_2()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .child(
                            div()
                                .id("md-about-close")
                                .px_3()
                                .py_1()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .text_sm()
                                .text_color(rgb(th().on_accent))
                                .bg(rgb(th().accent))
                                .hover(|s| s.bg(rgb(th().accent_hover)))
                                .child("关闭")
                                .on_click(cx.listener(
                                    |this, _: &gpui::ClickEvent, _, cx| {
                                        this.about_open = false;
                                        cx.notify();
                                    },
                                )),
                        ),
                );
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                            this.about_open = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 关窗确认层：盖在正文之上，三选一
            .child(if self.pending_close {
                let file_name = self
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "未命名文档".to_string());
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(th().mask))
                    .child(
                        div()
                            .w(px(380.0))
                            .p_5()
                            .rounded(px(10.0))
                            .bg(rgb(th().on_accent))
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(th().text))
                                    .child("有未保存的改动"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child({
                                        let n = self.dirty_tab_count();
                                        if n > 1 {
                                            format!(
                                                "{file_name} 等 {n} 个标签还没保存，关闭会丢掉刚才的修改。"
                                            )
                                        } else {
                                            format!("{file_name} 还没保存，关闭会丢掉刚才的修改。")
                                        }
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("md-cancel")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(6.0))
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(th().text))
                                            .hover(|s| s.bg(rgb(th().code_bg)))
                                            .child("取消")
                                            .on_click(cx.listener(Self::confirm_cancel)),
                                    )
                                    .child(
                                        div()
                                            .id("md-discard")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(6.0))
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(th().danger))
                                            .hover(|s| s.bg(rgb(th().code_bg)))
                                            .child("不保存")
                                            .on_click(cx.listener(Self::confirm_discard)),
                                    )
                                    .child(
                                        div()
                                            .id("md-save-close")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(6.0))
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(th().on_accent))
                                            .bg(rgb(th().accent))
                                            .hover(|s| s.bg(rgb(th().accent_hover)))
                                            .child("保存并关闭")
                                            .on_click(cx.listener(Self::confirm_save_and_close)),
                                    ),
                            ),
                    )
            } else {
                div()
            })
            // 快速打开（Ctrl+P）：输入过滤，↑↓ 选，Enter 或点行打开
            .child(if self.palette.open && !self.show_recent && !self.pending_close {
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
                    panel = panel.child(
                        div()
                            .py_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child(if self.path.is_none() {
                                "当前文档还没保存，先 Ctrl+S 再按 Ctrl+P"
                            } else {
                                "没有匹配的文件"
                            }),
                    );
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
                                .child(
                                    div()
                                        .text_base()
                                        .text_color(rgb(th().text))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(dir),
                                ),
                        );
                    if !snip.is_empty() {
                        row = row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(th().muted))
                                .child(snip),
                        );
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
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(th().muted))
                                    .child("反链"),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .text_color(rgb(th().text))
                                    .child(format!(
                                        "{} 处引用",
                                        self.palette.backlinks.len()
                                    )),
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
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child(where_),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(th().muted))
                                .child(snip),
                        );
                    if sel {
                        row = row.bg(rgb(th().code_bg));
                    }
                    row = row.on_click(cx.listener(
                        move |this, _: &gpui::ClickEvent, window, cx| {
                            this.palette.backlink_cur = i;
                            this.open_backlink(window, cx);
                        },
                    ));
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
                let hits = if n == 0 {
                    "0/0".to_string()
                } else {
                    format!("{}/{}", self.search_cur + 1, n)
                };
                let tab_hint = if self.replace_open {
                    "Tab 切换 · Ctrl+Enter 全部替换 · Esc 关闭"
                } else {
                    "Ctrl+H 替换 · Esc 关闭"
                };
                let mut panel = div()
                    .absolute()
                    .top(px(52.0))
                    .right(px(24.0))
                    .w(px(440.0))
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
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child("查找"),
                            )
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
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, _, cx| {
                                            this.find_prev();
                                            cx.notify();
                                        },
                                    )),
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
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, _, cx| {
                                            this.find_next();
                                            cx.notify();
                                        },
                                    )),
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
                                    .on_click(cx.listener(
                                        |this, _: &gpui::ClickEvent, _, cx| {
                                            this.close_find();
                                            cx.notify();
                                        },
                                    )),
                            ),
                    );
                if self.replace_open {
                    panel = panel
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(th().muted))
                                        .child("替换"),
                                )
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
                                        .on_click(cx.listener(
                                            |this, _: &gpui::ClickEvent, _, cx| {
                                                this.replace_current();
                                                cx.notify();
                                            },
                                        )),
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
                                        .child("全部")
                                        .on_click(cx.listener(
                                            |this, _: &gpui::ClickEvent, window, cx| {
                                                this.replace_all(&ReplaceAll, window, cx);
                                                cx.notify();
                                            },
                                        )),
                                ),
                        );
                }
                panel.child(
                    div()
                        .text_xs()
                        .text_color(rgb(th().muted))
                        .child(format!("Enter 下一个 · {tab_hint}")),
                )
            } else {
                div()
            })
            // 改名浮层（Ctrl+Shift+M）：输入新名字，回车确认
            .child(if self.rename_open && !self.pending_close {
                let panel = div()
                    .w(px(520.0))
                    .p_3()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_2()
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
                                    .child("重命名"),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .text_color(rgb(th().text))
                                    .child(format!("{}▏.md", self.rename_buf)),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(th().muted))
                            .child(if self.palette.ready() {
                                "全库指向这个名字的双链与链接会一起改 · Enter 确认 · Esc 取消"
                            } else {
                                "还没有索引：只改文件名，引用不会被改写"
                            }),
                    );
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
                            this.rename_open = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 最近打开浮层：盖一层遮罩，点空白处关掉，点一行就打开那个文件
            .child(if self.show_recent && !self.pending_close {
                let mut panel = div()
                    .w(px(540.0))
                    .p_4()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(th().text))
                            .child("最近打开"),
                    )
                    .child(
                        div()
                            .pb_2()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child("点一行打开；Ctrl+Shift+R 或点空白处收起"),
                    );
                for (i, p) in self.recent.iter().take(RECENT_MAX).enumerate() {
                    let target = p.clone();
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string());
                    let dir = p
                        .parent()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default();
                    panel = panel.child(
                        div()
                            .id(format!("md-recent-{i}"))
                            .flex()
                            .flex_col()
                            .px_2()
                            .py_1()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(th().code_bg)))
                            .child(
                                div()
                                    .text_base()
                                    .text_color(rgb(th().text))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(th().muted))
                                    .child(dir),
                            )
                            .on_click(cx.listener(
                                move |this, _: &gpui::ClickEvent, window, cx| {
                                    this.open_path(&target, window, cx);
                                },
                            )),
                    );
                }
                if self.recent.is_empty() {
                    panel = panel.child(
                        div()
                            .text_sm()
                            .text_color(rgb(th().muted))
                            .child("还没有打开过文件"),
                    );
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
                            this.show_recent = false;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
            // 代码块语言菜单：点语言标签弹出，点一项就换，点空白处收起
            .child(if let Some(idx) = self.lang_menu {
                let mut panel = div()
                    .w(px(300.0))
                    .p_3()
                    .rounded(px(10.0))
                    .bg(rgb(th().on_accent))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(th().text))
                            .child("代码块语言"),
                    );
                let cur = self
                    .editor
                    .doc
                    .blocks
                    .get(idx)
                    .and_then(|b| b.fence_info.clone())
                    .unwrap_or_default();
                // 两列排：17 个语言竖着排会把面板顶出屏幕
                let mut grid = div().flex().flex_row().gap_1();
                let mut col = div().flex().flex_col().gap_1().w(px(140.0));
                for (i, (label, name)) in LANGUAGES.iter().enumerate() {
                    let name_owned = name.to_string();
                    let picked = cur.eq_ignore_ascii_case(name);
                    let item = div()
                        .id(format!("md-lang-{i}"))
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
                        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                            this.set_lang(idx, Some(&name_owned), cx);
                        }));
                    col = col.child(item);
                    if i == LANGUAGES.len() / 2 {
                        grid = grid.child(col);
                        col = div().flex().flex_col().gap_1().w(px(140.0));
                    }
                }
                grid = grid.child(col);
                panel = panel.child(grid);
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
                            this.lang_menu = None;
                            cx.notify();
                        }),
                    )
                    .child(panel)
            } else {
                div()
            })
    }
}
