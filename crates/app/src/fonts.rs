//! 字体：CJK 字体加载与逐字测宽。
//!
//! `measure_chars` 的结果喂回 core 的 `Metrics`，排版正确性因此不依赖窗口。

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::theme::FONT_SIZE;
use gpui::{App, SharedString, TextRun, Window, font, px, rgb};

/// 实际加载成功的那个家族。绘制处一律问它，不去硬写「Microsoft YaHei」：
/// 万一 msyh.ttc 读不出来，注册进集合的是别的字体，再求 YaHei 只会落到系统兜底字面。
static FAMILY: OnceLock<SharedString> = OnceLock::new();

pub(crate) fn family() -> SharedString {
    FAMILY
        .get()
        .cloned()
        .unwrap_or_else(|| SharedString::from("Microsoft YaHei"))
}

pub(crate) fn load_cjk_font(cx: &mut App) -> bool {
    // 依次尝试常见中文字体，第一个能加载的即用
    let candidates = [
        (r"C:\Windows\Fonts\msyh.ttc", "Microsoft YaHei"),
        (r"C:\Windows\Fonts\deng.ttf", "DengXian"),
        (r"C:\Windows\Fonts\simhei.ttf", "SimHei"),
        (r"C:\Windows\Fonts\simsun.ttc", "SimSun"),
    ];
    // 粗体字面单独注册：msyh.ttc 里只有常规字重，
    // 不把 msyhbd.ttc 加进来，FontWeight::BOLD 就永远拿不到真粗体（只能靠假加粗）。
    let bold = [
        r"C:\Windows\Fonts\msyhbd.ttc",
        r"C:\Windows\Fonts\msyhbd_pc.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
    ];
    let mut ok = false;
    for (path, family) in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let fonts = vec![std::borrow::Cow::Owned(bytes)];
            if cx.text_system().add_fonts(fonts).is_ok() {
                let _ = FAMILY.set(SharedString::from(family));
                ok = true;
                break;
            }
        }
    }
    if ok {
        for path in bold {
            if let Ok(bytes) = std::fs::read(path) {
                let _ = cx
                    .text_system()
                    .add_fonts(vec![std::borrow::Cow::Owned(bytes)]);
            }
        }
    }
    ok
}

/// 一次性测量所有出现的字符的推进宽度：整串 shape 一次，
/// 用 x_for_index 的差值反推每个字符的宽度，然后喂给核心的 Metrics。
pub(crate) fn measure_chars(window: &mut Window, text: &str) -> HashMap<char, f32> {
    let mut map = HashMap::new();
    let mut chars: Vec<char> = text.chars().collect();
    chars.retain(|c| !c.is_control());
    chars.sort_unstable();
    chars.dedup();
    if chars.is_empty() {
        return map;
    }
    let sample: String = chars.iter().collect();
    let font = font(family().as_ref());
    let run = TextRun {
        len: sample.len(),
        font,
        color: rgb(0x000000).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window.text_system().shape_line(
        SharedString::from(sample.clone()),
        px(FONT_SIZE),
        &[run],
        None,
    );
    let mut byte = 0usize;
    for c in &chars {
        let next = byte + c.len_utf8();
        let w = shaped.x_for_index(next) - shaped.x_for_index(byte);
        map.insert(*c, f32::from(w).max(0.0));
        byte = next;
    }
    map
}
