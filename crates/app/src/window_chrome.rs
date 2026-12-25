//! 自绘标题栏的两个平台侧零件：
//!
//! 1. **窗口四边的缩放热区**（Windows）：`TitlebarOptions::appears_transparent` 让系统把标题栏
//!    与非客户区整块让给我们画，`WM_NCCALCSIZE` 之后 `DefWindowProc` 只报 1px 的缩放边，
//!    再加上标题栏顶端的 `WindowControlArea::Drag` 会先把顶边吃掉——结果就是窗口拖得动、却
//!    几乎没法用鼠标改大小。这里装一个 `SetWindowSubclass` 子类化过程，在 gpui 看到消息之前
//!    直接用 `WM_NCHITTEST` 回八方向的缩放码，厚度按系统边框度量 + DPI 算。
//! 2. **右上角三个按钮**（最小化 / 最大化 / 关闭）：必须用 `WindowControlArea`
//!    （`Min`/`Max`/`Close`）而不是自己 `on_click` 调 API——只有走 `HTMINBUTTON` 一类命中码，
//!    Windows 才会给最大化按钮挂出 Snap Layouts 飞出层，也才会把 `WM_NCLBUTTON*` 的
//!    双击、右键系统菜单这些行为接上。
//!
//! 非 Windows 平台：缩放热区交给窗口管理器（服务器端装饰），按钮用
//! `Window::minimize_window` / `zoom_window` / `remove_window` 直接调。

use gpui::prelude::*;
use gpui::{AnyElement, Window, WindowControlArea, div, px, rgb};

use crate::theme::Theme;

/// 标题栏高度：菜单、标签、按钮共用这一行。与 FastCompare 统一成 32——
/// 自绘标题栏比「系统标题栏 32 + 菜单 30」省 30px，两个工具的窗口骨架看起来才是一套。
pub const TITLEBAR_H: f32 = 32.0;

/// Windows：给窗口装上「四边可缩放」的子类化过程。其它平台什么都不做。
///
/// 幂等：同 `SUBCLASS_ID` 重复装只会替换回调，不会叠加消息链。
pub fn install_resize(window: &Window) {
    #[cfg(windows)]
    win_resize::install(window);
    #[cfg(not(windows))]
    let _ = window;
}

/// Windows：给窗口「隐身 / 现身」。
///
/// GPUI 在 DirectComposition 下建的窗口带 `WS_EX_NOREDIRECTIONBITMAP`，表面完全靠自己
/// 提交的帧。而开窗流程是「先 `SetWindowPlacement` 让窗口可见，再由渲染循环出首帧」，
/// 这中间那段空窗期窗口没有像素，会直接透出它后面的窗口——用户看到的就是「打开时别的
/// 窗口闪了一下」。开窗前先 cloak 掉，等首帧画完再摘掉，窗口一出现就是完整的。
///
/// 幂等，失败静默（cloak 只是锦上添花，不能因为它导致开不了窗）。
pub fn set_cloaked(window: &Window, cloaked: bool) {
    #[cfg(windows)]
    win_resize::set_cloaked(window, cloaked);
    #[cfg(not(windows))]
    let _ = (window, cloaked);
}

/// 三个窗口按钮的固定总宽（46 × 3，与 FastCompare 同尺寸）。标题栏排布要预留，别靠「大概」估。
pub const BUTTONS_W: f32 = 138.0;

/// 标题栏右侧图标按钮（`◐` 主题、`⚙` 设置）的宽度，与 FastCompare 一致
pub const ICON_BTN_W: f32 = 40.0;

/// 右上角三个窗口按钮。`bg`/`fg` 由调用方给，跟着主题走。
///
/// 返回的三个按钮已经是 `WindowControlArea` 元素，**不要**再套
/// `on_mouse_down(stop_propagation)`——那会把 `HTCAPTION` 的命中链断掉，Snap Layouts 就没了。
pub fn window_buttons(theme: Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .h_full()
        .flex_none()
        .child(button(
            "md-win-min",
            "—",
            WindowControlArea::Min,
            theme,
            false,
        ))
        .child(button(
            "md-win-max",
            "▢",
            WindowControlArea::Max,
            theme,
            false,
        ))
        .child(button(
            "md-win-close",
            "✕",
            WindowControlArea::Close,
            theme,
            true,
        ))
        .into_any_element()
}

/// 单个按钮：46×整行高，命中区由 `WindowControlArea` 决定，`occlude` 挡住下面的拖拽区。
///
/// 46 与 FastCompare 一致：三个按钮的宽度、字形、hover 色在两个工具里应完全一样，
/// 否则并排开着两个窗口时，右上角会一眼看出是两个人画的。
fn button(
    id: &'static str,
    glyph: &'static str,
    area: WindowControlArea,
    theme: Theme,
    danger: bool,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(46.0))
        .h_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.0))
        .text_color(rgb(theme.muted))
        .occlude()
        .window_control_area(area)
        .hover(move |s| {
            let s = s.bg(if danger {
                rgb(0xe81123)
            } else {
                rgb(theme.code_bg)
            });
            s.text_color(if danger {
                rgb(0xffffff)
            } else {
                rgb(theme.text)
            })
        })
        .child(glyph)
}

/// 标题栏里的空白拖拽区：双击最大化 / 还原由系统处理（`HTCAPTION` 自带）。
///
/// 注意：不要给「撑满剩余空间的空 div」单独设 `flex_1 + Drag`——实测 gpui 0.3.0 会把它
/// 算成整行宽，右侧的窗口按钮被挤出可视区、看起来像没画。拖拽区一律挂在**整行**上，
/// 需要点击的子元素各自 `.occlude()` / 自带 hitbox 即可盖住它。
pub fn make_draggable<E: InteractiveElement>(row: E) -> E {
    row.window_control_area(WindowControlArea::Drag)
}

/// 现在是最大化吗——按钮图标要用它选 `□` / `❐`。
#[allow(dead_code)]
pub fn is_maximized(window: &Window) -> bool {
    window.is_maximized()
}

/// 声明 Per-Monitor V2 DPI 感知。**必须在开窗之前调**。
///
/// 没有这一步时 Windows 把进程当 DPI 不感知（或 System 感知），把 1500×1000@200% 的屏幕
/// 虚拟成 750×500 报给程序：gpui 于是按 1.0 缩放布局整窗，再把结果 1:1 画到 2 倍像素屏上，
/// 表现就是「整个界面放大一倍、右侧被切掉、窗口按钮跑到屏幕外」。
pub fn init_dpi() {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
}

#[cfg(windows)]
mod win_resize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::core::BOOL;
    use windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute},
            Gdi::ScreenToClient,
        },
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::{
                GetClientRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP,
                HTTOPLEFT, HTTOPRIGHT, IsZoomed, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME,
                WM_NCHITTEST,
            },
        },
    };

    /// 子类化标识：同一窗口重复安装时替换回调，不会串成一条链。
    const SUBCLASS_ID: usize = 1;
    /// 热区最小厚度（物理像素，96 DPI 下 6px；高 DPI 按比例放大）
    const MIN_GRAB_THICKNESS: i32 = 6;

    pub(super) fn install(window: &gpui::Window) {
        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);
        }
    }

    pub(super) fn set_cloaked(window: &gpui::Window, cloaked: bool) {
        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        let value = BOOL::from(cloaked);
        // DWMWA_CLOAK：让 DWM 停止合成这个窗口（不显示），但窗口照常收消息、照常绘制。
        // 失败就静默——cloak 只是消闪，不能因为它影响开窗。
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CLOAK,
                &value as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<BOOL>() as u32,
            );
        }
    }

    fn window_hwnd(window: &gpui::Window) -> Option<HWND> {
        let handle = <gpui::Window as HasWindowHandle>::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut core::ffi::c_void)),
            _ => None,
        }
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _subclass_id: usize,
        _ref_data: usize,
    ) -> LRESULT {
        if message == WM_NCHITTEST
            && let Some(code) = unsafe { resize_hit_test(hwnd, lparam) }
        {
            return LRESULT(code as isize);
        }
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    /// 鼠标落在窗口四边的哪一段？不在边上返回 `None`，交回 gpui 自己判。
    unsafe fn resize_hit_test(hwnd: HWND, lparam: LPARAM) -> Option<u32> {
        // 最大化时整窗都是「不可缩放」的状态，热区一律不管，否则双击标题栏还原会失灵
        if unsafe { IsZoomed(hwnd) }.as_bool() {
            return None;
        }

        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let min_grab = ((MIN_GRAB_THICKNESS as f32) * (dpi as f32 / 96.0)).round() as i32;
        let border_x = (unsafe { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) }
            + unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) })
        .max(min_grab);
        let border_y = (unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) }
            + unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) })
        .max(min_grab);

        // lparam 里是屏幕坐标的低 16 位有符号 x / 高 16 位有符号 y
        let mut point = POINT {
            x: (lparam.0 & 0xffff) as u16 as i16 as i32,
            y: (((lparam.0 >> 16) & 0xffff) as u16 as i16) as i32,
        };
        unsafe {
            let _ = ScreenToClient(hwnd, &mut point);
        };

        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd, &mut rect) }.ok()?;

        let on_left = point.x < border_x;
        let on_right = point.x >= rect.right - border_x;
        let on_top = point.y < border_y;
        let on_bottom = point.y >= rect.bottom - border_y;

        match (on_top, on_bottom, on_left, on_right) {
            (true, _, true, _) => Some(HTTOPLEFT),
            (true, _, _, true) => Some(HTTOPRIGHT),
            (_, true, true, _) => Some(HTBOTTOMLEFT),
            (_, true, _, true) => Some(HTBOTTOMRIGHT),
            (true, _, _, _) => Some(HTTOP),
            (_, true, _, _) => Some(HTBOTTOM),
            (_, _, true, _) => Some(HTLEFT),
            (_, _, _, true) => Some(HTRIGHT),
            _ => None,
        }
    }
}
