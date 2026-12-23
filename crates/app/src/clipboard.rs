//! 剪贴板：Markdown / HTML / 图片三种形态。
//!
//! 为什么自己写一层：gpui 0.3.0 在 Windows 上只搬 `CF_UNICODETEXT` 和图片，
//! 既不管 `CF_HTML`、也不派发 Ctrl+C / Ctrl+V。结果是「从网页粘进来只剩纯文本」
//! 「复制出去粘进 Word 没有结构」——这两件恰好是 Typora 用户迁移过来的第一痛点。
//!
//! 口径：
//! - **写**：Windows 侧一次开剪贴板同时放 `CF_UNICODETEXT`（Markdown 原文，
//!   纯文本编辑器拿到的就是 md）和 `CF_HTML`（带结构的片段，Word/网页拿到的
//!   是排版）。两个格式必须在同一次 `OpenClipboard` 里写，分开写第二次会把
//!   第一次的内容清掉。
//! - **读**：优先看 `CF_HTML`（智能粘贴：HTML → Markdown 交给 `import::html_to_md`），
//!   没有就退纯文本；带图（PNG/DIB 等）就存进 `<文档名>.assets/` 再插图。
//! - 非 Windows 平台退化成纯文本读写，不假装支持 HTML。

use gpui::{App, ClipboardEntry};

/// 从剪贴板读出来的一份内容。三者可以同时存在（浏览器复制富文本时就是
/// `CF_HTML` + `CF_UNICODETEXT` 并存）。
#[derive(Default, Debug, Clone)]
pub(crate) struct Pasted {
    pub text: String,
    pub html: Option<String>,
    /// (扩展名, 原始字节)
    pub image: Option<(String, Vec<u8>)>,
}

impl Pasted {
    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty() && self.html.is_none() && self.image.is_none()
    }
}

/// 扩展名按字节的真实格式给（剪贴板里 DIB 已经被 gpui 转成 BMP）。
fn ext_of(format: gpui::ImageFormat) -> &'static str {
    use gpui::ImageFormat::*;
    match format {
        Png => "png",
        Jpeg => "jpg",
        Gif => "gif",
        Bmp => "bmp",
        Webp => "webp",
        Svg => "svg",
        // gpui 还有 Tiff / Ico / Pnm：少见，按原字节落盘，前缀用通用后缀
        _ => "bin",
    }
}

/// 读剪贴板：文本 + HTML 味道 + 图片（谁有给谁）。
pub(crate) fn read(cx: &App) -> Pasted {
    let mut out = Pasted::default();
    if let Some(item) = cx.read_from_clipboard() {
        for e in item.entries {
            match e {
                ClipboardEntry::String(s) => {
                    if out.text.is_empty() {
                        out.text = s.text.clone();
                    }
                }
                ClipboardEntry::Image(img) if out.image.is_none() => {
                    out.image = Some((ext_of(img.format).to_string(), img.bytes.clone()));
                }
                ClipboardEntry::Image(_) => {}
                _ => {}
            }
        }
    }
    out.html = read_html();
    out
}

/// 写剪贴板：`md` 是纯文本味道，`html` 是富文本味道（片段，不带 `<head>`）。
pub(crate) fn write(cx: &App, md: &str, html: Option<&str>) {
    #[cfg(windows)]
    {
        if win::write(md, html) {
            return;
        }
    }
    // 非 Windows，或者 Win32 那一步没成功：至少把纯文本放进去
    // （CF_HTML 只有 Windows 能带，别的平台这个参数就用不上）
    let _ = html;
    let _ = &cx;
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(md.to_string()));
}

/// 只写纯文本（粘纯文本、复制代码块用）。
pub(crate) fn write_text(cx: &App, text: &str) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_string()));
}

// ---------- CF_HTML 的拼装与解析（纯字符串，可单测） ----------

#[cfg_attr(not(windows), allow(dead_code))] // Linux 上只有单测用到
const HTML_HEAD: &str = "<html><body>\r\n<!--StartFragment-->";
#[cfg_attr(not(windows), allow(dead_code))]
const HTML_TAIL: &str = "<!--EndFragment-->\r\n</body></html>";

/// 拼一份 `CF_HTML` 剪贴板内容。
///
/// 头里的四个偏移是**字节**偏移（从整份内容的第 0 个字节算起，包含头本身），
/// 各占 10 位定宽——定宽是必须的，否则算偏移要先知道头的长度、算完长度又变了。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn html_payload(fragment: &str) -> String {
    let mut head = String::from(
        "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\n\
         StartFragment:0000000000\r\nEndFragment:0000000000\r\n",
    );
    let start_html = head.len();
    let start_frag = start_html + HTML_HEAD.len();
    let end_frag = start_frag + fragment.len();
    let end_html = end_frag + HTML_TAIL.len();
    let put = |head: &mut String, field: &str, value: usize| {
        let padded = format!("{value:010}");
        *head = head.replacen(
            &format!("{field}:0000000000"),
            &format!("{field}:{padded}"),
            1,
        );
    };
    put(&mut head, "StartHTML", start_html);
    put(&mut head, "EndHTML", end_html);
    put(&mut head, "StartFragment", start_frag);
    put(&mut head, "EndFragment", end_frag);
    format!("{head}{HTML_HEAD}{fragment}{HTML_TAIL}")
}

/// 从一份 `CF_HTML` 内容里取出片段（`<!--StartFragment-->` 之间那段）。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn fragment_of(payload: &str) -> Option<String> {
    let num = |field: &str| -> Option<usize> {
        let at = payload.find(field)?;
        let rest = &payload[at + field.len()..];
        let rest = rest.strip_prefix(':')?;
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        // 畸形的头部能写出几百位数字：解析失败或超出正文长度一律不信
        let n: usize = digits.parse().ok()?;
        (n <= payload.len()).then_some(n)
    };
    let start = num("StartFragment")?;
    let end = num("EndFragment")?;
    if start >= end || end > payload.len() {
        return None;
    }
    // 偏移是别人写进来的，不保证落在 UTF-8 字符边界上（按 UTF-16 计数、
    // 或读回时走过 `from_utf8_lossy` 都可能偏）：切在汉字中间会直接 panic
    if !payload.is_char_boundary(start) || !payload.is_char_boundary(end) {
        return None;
    }
    Some(payload[start..end].to_string())
}

// ---------- Windows：一次开剪切板写两种格式，读 HTML 味道 ----------

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
        SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    use windows::core::w;

    fn html_format() -> u32 {
        // `RegisterClipboardFormatW` 是幂等的：同一个名字永远返回同一个 id
        unsafe { RegisterClipboardFormatW(w!("HTML Format")) }
    }

    /// 把一段字节按 `format` 交给系统。成功后内存归系统所有，不能再 free。
    /// 返回 `false` 表示这一步没成，调用方要能察觉（别静默留下空剪贴板）。
    unsafe fn put(bytes: &[u8], format: u32) -> bool {
        let alloc = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) };
        let Ok(global) = alloc else {
            return false;
        };
        let ptr = unsafe { GlobalLock(global) };
        if ptr.is_null() {
            return false;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as _, bytes.len());
            let _ = GlobalUnlock(global);
            SetClipboardData(format, Some(HANDLE(global.0))).is_ok()
        }
    }

    /// 写：纯文本（Markdown）+ HTML 味道。返回 false 表示纯文本都没写进去，
    /// 调用方退 gpui（此时剪贴板已被 `EmptyClipboard` 清空，不补就粘不出东西）。
    pub(super) fn write(md: &str, html: Option<&str>) -> bool {
        unsafe {
            if OpenClipboard(None).is_err() {
                return false;
            }
            let mut ok = false;
            if EmptyClipboard().is_ok() {
                let text = md
                    .replace('\0', " ")
                    .replace("\r\n", "\n")
                    .replace('\n', "\r\n");
                let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
                let bytes = std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * std::mem::size_of::<u16>(),
                );
                ok = put(bytes, CF_UNICODETEXT.0 as u32);
                // 纯文本成了再补 HTML 味道：这条失败只是「粘进 Word 没样式」，
                // 不该把已经放好的纯文本一起作废
                if ok {
                    if let Some(frag) = html {
                        let payload = super::html_payload(frag);
                        put(payload.as_bytes(), html_format());
                    }
                }
            }
            let _ = CloseClipboard();
            ok
        }
    }

    /// 读 `HTML Format` 寄存器格式：浏览器/Word 复制时写的就是它。
    pub(super) fn read_html() -> Option<String> {
        let format = html_format();
        unsafe {
            if OpenClipboard(None).is_err() {
                return None;
            }
            let out = (|| {
                let handle = GetClipboardData(format).ok()?;
                let global = windows::Win32::Foundation::HGLOBAL(handle.0);
                let size = GlobalSize(global);
                if size == 0 {
                    return None;
                }
                let ptr = GlobalLock(global);
                if ptr.is_null() {
                    return None;
                }
                let bytes = std::slice::from_raw_parts(ptr as *const u8, size);
                let text = String::from_utf8_lossy(bytes).to_string();
                let _ = GlobalUnlock(global);
                super::fragment_of(&text)
            })();
            let _ = CloseClipboard();
            out
        }
    }
}

#[cfg(windows)]
fn read_html() -> Option<String> {
    win::read_html()
}

#[cfg(not(windows))]
fn read_html() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_payload_offsets_point_at_the_fragment() {
        let frag = "<p>你好，<strong>世界</strong></p>";
        let p = html_payload(frag);
        // 头里四个偏移都必须是 10 位定宽
        for field in ["StartHTML", "EndHTML", "StartFragment", "EndFragment"] {
            let at = p.find(field).unwrap();
            let digits = &p[at + field.len() + 1..at + field.len() + 11];
            assert!(
                digits.chars().all(|c| c.is_ascii_digit()),
                "{field} 不是 10 位数字：{digits}"
            );
        }
        assert_eq!(fragment_of(&p).as_deref(), Some(frag));
        // 偏移按字节算：中文一个字符 3 字节，切片不能切在字符中间
        let start: usize = p[p.find("StartFragment:").unwrap() + 14..][..10]
            .parse()
            .unwrap();
        assert_eq!(&p[start..start + frag.len()], frag);
    }

    #[test]
    fn fragment_of_rejects_broken_payloads() {
        assert!(fragment_of("没有头").is_none());
        assert!(fragment_of("StartFragment:10\r\nEndFragment:5\r\n").is_none());
        assert!(fragment_of("StartFragment:10\r\nEndFragment:9999\r\n").is_none());
    }

    /// 偏移是外部程序写进来的：落在汉字中间必须认栽返回 None，不能 panic
    #[test]
    fn fragment_of_rejects_offsets_inside_a_char() {
        let p = html_payload("<p>中文</p>");
        let start: usize = p[p.find("StartFragment:").unwrap() + 14..][..10]
            .parse()
            .unwrap();
        // `>` 后面紧跟 `中`（3 字节），偏移 +1 就切在它中间
        let broken = format!(
            "StartFragment:{:010}\r\nEndFragment:{:010}\r\n{}",
            start + 1,
            start + 4,
            &p[start..]
        );
        assert!(fragment_of(&broken).is_none(), "切在字符中间应当放弃");
        // 几十位数字的畸形头也只是 None，不炸
        let huge = format!("StartFragment:{}\r\nEndFragment:20\r\n", "9".repeat(40));
        assert!(fragment_of(&huge).is_none());
    }

    #[test]
    fn roundtrip_keeps_markdown_inside_html() {
        let frag = "<h1>标题</h1>\n<p>正文 <code>a&lt;b</code></p>";
        let p = html_payload(frag);
        assert!(p.starts_with("Version:0.9\r\n"));
        assert_eq!(fragment_of(&p).as_deref(), Some(frag));
    }
}
