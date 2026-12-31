//! GPUI headless 测试冒烟（计划里的 T3）。
//!
//! 目的只有一个：确认我们钉死的 `gpui = 0.3.0` + `test-support` 在这台机器上能
//! 无窗口跑起来、能模拟点击与按键。之前所有交互验证都靠 `MARKDOCS_*` 环境变量摆
//! 状态再截图（合成鼠标打不到 GPUI 窗口），这里把这层补上。
//!
//! 两个断言分别对应后续要迁移的真实场景：
//! - 点击能落到具体元素、并触发它自己的 `on_click` → 标签栏切标签、`×` 关标签、菜单项
//! - 按键能派发到已绑定的 action → `Ctrl+W` 关标签、`Ctrl+Tab` 切标签

use gpui::{
    App, Context, Entity, FocusHandle, Focusable, IntoElement, KeyBinding, Modifiers, MouseButton,
    Render, TestAppContext, Window, actions, div, point, prelude::*, px,
};

actions!(markdocs_probe, [Bump, PlainMove, ShiftSelect]);

/// Shift+方向键能不能落到它自己的绑定上（`shift-right` 与 `right` 同时存在时不该互相串台）
struct ShiftProbe {
    focus: FocusHandle,
    plain: u32,
    sel: u32,
}

impl Focusable for ShiftProbe {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ShiftProbe {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .key_context("ShiftProbe")
            .on_action(cx.listener(|v, _: &PlainMove, _, cx| {
                v.plain += 1;
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &ShiftSelect, _, cx| {
                v.sel += 1;
                cx.notify();
            }))
    }
}

#[gpui::test]
fn shift_arrow_reaches_its_own_binding(cx: &mut TestAppContext) {
    cx.update(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("right", PlainMove, Some("ShiftProbe")),
            KeyBinding::new("shift-right", ShiftSelect, Some("ShiftProbe")),
            KeyBinding::new("shift-down", ShiftSelect, Some("ShiftProbe")),
        ]);
    });
    let (view, vcx) = cx.add_window_view(|window, cx| {
        let view = ShiftProbe {
            focus: cx.focus_handle(),
            plain: 0,
            sel: 0,
        };
        window.focus(&view.focus, cx);
        view
    });

    vcx.simulate_keystrokes("shift-right");
    vcx.simulate_keystrokes("shift-down");

    let (plain, sel) = vcx.update(|_window, cx| {
        let v = view.read(cx);
        (v.plain, v.sel)
    });
    assert_eq!(plain, 0, "Shift+方向被当成了无修饰的方向键");
    assert_eq!(sel, 2, "Shift+方向没有派发到扩选动作");
}

/// 一个最小的可点、可按的视图：点一下 `hit` 加一，按 `Ctrl+B` 让 `bumped` 加十。
struct Probe {
    focus: FocusHandle,
    hit: u32,
    bumped: u32,
}

impl Focusable for Probe {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Probe {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Probe")
            .on_action(cx.listener(|v, _: &Bump, _, cx| {
                v.bumped += 10;
                cx.notify();
            }))
            .child(
                div()
                    .id("probe-hot")
                    .w(px(120.0))
                    .h(px(40.0))
                    .bg(gpui::rgb(0x336699))
                    // 标签栏切标签走的就是这条路径
                    .on_click(cx.listener(|v, _: &gpui::ClickEvent, _, cx| {
                        v.hit += 1;
                        cx.notify();
                    })),
            )
    }
}

fn probe(cx: &mut TestAppContext) -> (Entity<Probe>, &mut gpui::VisualTestContext) {
    cx.update(|cx: &mut App| {
        cx.bind_keys([KeyBinding::new("ctrl-b", Bump, Some("Probe"))]);
    });
    let (view, vcx) = cx.add_window_view(|window, cx| {
        let view = Probe {
            focus: cx.focus_handle(),
            hit: 0,
            bumped: 0,
        };
        window.focus(&view.focus, cx);
        view
    });
    (view, vcx)
}

#[gpui::test]
fn headless_click_reaches_the_element(cx: &mut TestAppContext) {
    let (view, vcx) = probe(cx);
    // 坐标落在 probe-hot 那块 120×40 里
    vcx.simulate_click(point(px(20.0), px(20.0)), Modifiers::none());
    let hit = vcx.update(|_window, cx| view.read(cx).hit);
    assert_eq!(hit, 1, "点击没有落到元素自己的 on_click 上");
}

#[gpui::test]
fn headless_keystroke_reaches_the_bound_action(cx: &mut TestAppContext) {
    let (view, vcx) = probe(cx);
    vcx.simulate_keystrokes("ctrl-b");
    let bumped = vcx.update(|_window, cx| view.read(cx).bumped);
    assert_eq!(bumped, 10, "按键没有派发到已绑定的 action");
}

#[gpui::test]
fn simulate_mouse_down_reaches_the_window(cx: &mut TestAppContext) {
    // 拖动标签重排走的是 mouse_down + mouse_move + mouse_up，
    // 单独验一次按下：能进到窗口就算这条链可用。
    let (_view, vcx) = probe(cx);
    vcx.simulate_event(gpui::MouseDownEvent {
        position: point(px(8.0), px(8.0)),
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
}
