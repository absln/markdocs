//! 图片：路径解析、文件头尺寸、解码、远程图重试策略。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui::RenderImage;

use crate::net;

/// 同一个 URL 最多试几次
pub const REMOTE_MAX_TRIES: u32 = 2;
/// 失败后的冷却（秒）：这段时间内不再发请求，只画占位框
pub const REMOTE_COOLDOWN_SECS: u64 = 30;
/// 失败表上限：文档里贴几十上百个外链图，表不能无限长
pub const REMOTE_TABLE_CAP: usize = 256;
/// 单次抓取超时
const REMOTE_TIMEOUT_MS: i32 = 8000;

/// (url, 已试次数, 上次失败时刻)
static REMOTE_FAILS: Mutex<VecDeque<(String, u32, Instant)>> = Mutex::new(VecDeque::new());

/// 记一次失败；同 URL 直接累加，新条目满了就丢最旧的
pub(crate) fn note_remote_fail(url: &str) {
    let Ok(mut q) = REMOTE_FAILS.lock() else {
        return;
    };
    if let Some(i) = q.iter().position(|(u, _, _)| u == url) {
        let (u, n, _) = q.remove(i).unwrap();
        q.push_back((u, n + 1, Instant::now()));
        return;
    }
    q.push_back((url.to_string(), 1, Instant::now()));
    while q.len() > REMOTE_TABLE_CAP {
        q.pop_front();
    }
}

/// 冷却期内：不再发请求，直接给占位框
pub(crate) fn remote_cooling(url: &str) -> bool {
    let Ok(q) = REMOTE_FAILS.lock() else {
        return false;
    };
    q.iter().any(|(u, n, t)| {
        u == url && *n >= REMOTE_MAX_TRIES && t.elapsed().as_secs() < REMOTE_COOLDOWN_SECS
    })
}

/// 手动重试：把这条记录清掉，下一帧重新抓
pub(crate) fn clear_remote_fail(url: &str) {
    if let Ok(mut q) = REMOTE_FAILS.lock() {
        q.retain(|(u, _, _)| u != url);
    }
}

/// 这条 URL 已经失败过（给绘制层决定画不画「点击重试」）
pub(crate) fn remote_failed(url: &str) -> bool {
    REMOTE_FAILS
        .lock()
        .map(|q| q.iter().any(|(u, _, _)| u == url))
        .unwrap_or(false)
}

/// 冷却已经过去、值得再试一次（轮询据此主动叫醒窗口，
/// 否则用户不碰键盘鼠标就永远看不到图回来）
pub(crate) fn retry_due() -> bool {
    REMOTE_FAILS
        .lock()
        .map(|q| {
            q.iter().any(|(_, n, t)| {
                *n >= REMOTE_MAX_TRIES && t.elapsed().as_secs() >= REMOTE_COOLDOWN_SECS
            })
        })
        .unwrap_or(false)
}

/// 当前文档所属的项目根（`project.md` 所在目录）。打开文件时由 `open_path` 写入，
/// 图片按相对路径找不到时用它兜底递归搜同名文件 —— 项目里图片常放在
/// `assets/`、`images/` 这类子目录，源文件只写 `![](logo.png)`。
static DOC_ROOT: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

pub(crate) fn set_doc_root(root: Option<std::path::PathBuf>) {
    if let Ok(mut g) = DOC_ROOT.lock() {
        *g = root;
    }
}

fn doc_root() -> Option<std::path::PathBuf> {
    DOC_ROOT.lock().ok().and_then(|g| g.clone())
}

pub(crate) fn resolve_image_path(
    url: &str,
    base_dir: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("data:") {
        return None;
    }
    let p = std::path::PathBuf::from(url.trim());
    if p.is_absolute() {
        return Some(p);
    }
    let base = base_dir
        .map(|d| d.to_path_buf())
        .or_else(|| std::env::current_dir().ok())?;
    // 先按文档所在目录解析；没命中再按项目根递归找同名文件
    if let Some(hit) = markdocs_core::project::resolve_image(&base, doc_root().as_deref(), url) {
        return Some(hit);
    }
    Some(base.join(p))
}

/// 只读文件头拿尺寸，不解码整张图 —— 打开大文档时用它占位。
///
/// `scale` 是窗口的缩放因子（200% 屏 = 2.0）。图片像素要除以它再当逻辑像素用，
/// 否则一张 420px 宽的图在 200% 屏上会被拉到 840 设备像素，糊成一片——那正是
/// 「1 像素 = 1 逻辑像素」这段原型期的遗留问题。
pub(crate) fn image_size(
    url: &str,
    base_dir: Option<&std::path::Path>,
    scale: f32,
) -> Option<(f32, f32)> {
    let s = if scale > 0.0 { scale } else { 1.0 };
    if net::is_remote(url) {
        // 远程图没法只读文件头：解码过的用真实尺寸，没解过的先给一块 16:9 的预留位，
        // 等图到了绘制层再按真实比例居中塞进去（见 draw.rs 的图片分支）
        let (w, h) = cached_size(url).unwrap_or((1280, 720));
        return Some((w as f32 / s, h as f32 / s));
    }
    let path = resolve_image_path(url, base_dir)?;
    let (w, h) = image::image_dimensions(&path).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    Some((w as f32 / s, h as f32 / s))
}

/// 远程图解码成功后记一笔像素尺寸，排版下一轮就能用真实比例
static REMOTE_SIZE: Mutex<Vec<(String, u32, u32)>> = Mutex::new(Vec::new());

pub(crate) fn cached_size(url: &str) -> Option<(u32, u32)> {
    REMOTE_SIZE
        .lock()
        .ok()?
        .iter()
        .find(|(u, _, _)| u == url.trim())
        .map(|(_, w, h)| (*w, *h))
}

/// 解码成 GPUI 能画的位图。远程图走 `net`，失败记进失败表。
///
/// 注意 `RenderImage` 要的是 **BGRA**，而 `image` 解出来是 RGBA，
/// 得手动交换 R/B 通道 —— 漏了这一步整张图会红蓝互换。
pub(crate) fn load_image(
    url: &str,
    base_dir: Option<&std::path::Path>,
) -> Option<Arc<RenderImage>> {
    if net::is_remote(url) {
        return load_remote(url.trim());
    }
    let path = resolve_image_path(url, base_dir)?;
    let bytes = std::fs::read(&path).ok()?;
    decode(&bytes).map(|(img, _, _)| img)
}

/// 远程图：抓字节 → 解码。失败写表，冷却期内调用方连这里都不该进。
pub(crate) fn load_remote(url: &str) -> Option<Arc<RenderImage>> {
    fetch_remote(url).ok()
}

/// 抓 + 解码，失败顺手记表。返回 Err 表示「这次没拿到」，具体原因不细分
fn fetch_remote(url: &str) -> Result<Arc<RenderImage>, ()> {
    let bytes = net::get(url, REMOTE_TIMEOUT_MS).map_err(|_| note_remote_fail(url))?;
    let Some((img, w, h)) = decode(&bytes) else {
        // 取回来了但不是能解的图（401 页面、防盗链 HTML…）也算失败
        note_remote_fail(url);
        return Err(());
    };
    if let Ok(mut t) = REMOTE_SIZE.lock() {
        t.retain(|(u, _, _)| u != url);
        t.push((url.to_string(), w, h));
        while t.len() > REMOTE_TABLE_CAP {
            t.remove(0);
        }
    }
    Ok(img)
}

/// 正在后台抓的 URL（同一张图不会重复起线程）
static REMOTE_JOBS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// 抓完待取的结果
static REMOTE_DONE: Mutex<Vec<(String, Option<Arc<RenderImage>>)>> = Mutex::new(Vec::new());

/// 起一个后台线程去抓图；已经在抓就返回 false。
///
/// 为什么要线程：WinHTTP 是阻塞的，一次握手 + 下载实测能到几秒。
/// 放在渲染线程上，打开一篇带十个外链图的文档就会卡成假死 —— 那比没有图更糟。
pub(crate) fn start_remote(url: &str) -> bool {
    let url = url.trim();
    {
        let Ok(mut jobs) = REMOTE_JOBS.lock() else {
            return false;
        };
        if jobs.iter().any(|u| u == url) {
            return false;
        }
        jobs.push(url.to_string());
    }
    let owned = url.to_string();
    std::thread::spawn(move || {
        let got = fetch_remote(&owned).ok();
        if let Ok(mut done) = REMOTE_DONE.lock() {
            // 表也别无限长：丢最旧的
            while done.len() >= REMOTE_TABLE_CAP {
                done.remove(0);
            }
            done.push((owned.clone(), got));
        }
        if let Ok(mut jobs) = REMOTE_JOBS.lock() {
            jobs.retain(|u| u != &owned);
        }
    });
    true
}

/// 后台抓完的结果（渲染前每帧取一次，取完即清）
pub(crate) fn take_remote_done() -> Vec<(String, Option<Arc<RenderImage>>)> {
    REMOTE_DONE
        .lock()
        .map(|mut d| std::mem::take(&mut *d))
        .unwrap_or_default()
}

/// 还有没有在飞的请求（渲染层据此决定要不要继续请求重绘）
pub(crate) fn remote_busy() -> bool {
    REMOTE_JOBS.lock().map(|j| !j.is_empty()).unwrap_or(false)
}

fn decode(bytes: &[u8]) -> Option<(Arc<RenderImage>, u32, u32)> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w0, h0) = (img.width(), img.height());
    let mut rgba = img.into_rgba8();
    // BGRA：每个像素四个字节，整体换一次 0/2 通道
    let (px, _) = rgba.as_chunks_mut::<4>();
    for p in px {
        p.swap(0, 2);
    }
    let frame = image::Frame::new(rgba);
    Some((Arc::new(RenderImage::new([frame])), w0, h0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 这两个用例都改全表的 `REMOTE_FAILS`，测试线程并行跑时互相清表就会假红，
    /// 所以用一把锁把它们排成串行。
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 失败表：两次之内不算冷却，达到上限后进入冷却；清掉就重来
    #[test]
    fn fail_table_counts_and_cools_down() {
        let _guard = serial();
        let u = "https://example.invalid/a.png";
        clear_remote_fail(u);
        assert!(!remote_cooling(u));
        note_remote_fail(u);
        assert!(remote_failed(u));
        assert!(!remote_cooling(u), "只失败一次还不该冷却，得再给一次机会");
        note_remote_fail(u);
        assert!(remote_cooling(u), "两次都失败 → 冷却");
        clear_remote_fail(u);
        assert!(
            !remote_cooling(u) && !remote_failed(u),
            "手动重试要能清掉记录"
        );
    }

    #[test]
    fn fail_table_is_capped() {
        let _guard = serial();
        if let Ok(mut q) = REMOTE_FAILS.lock() {
            q.clear();
        }
        for i in 0..(REMOTE_TABLE_CAP + 20) {
            note_remote_fail(&format!("https://example.invalid/{i}.png"));
        }
        let len = REMOTE_FAILS.lock().map(|q| q.len()).unwrap_or(0);
        assert_eq!(len, REMOTE_TABLE_CAP, "失败表最多 {} 条", REMOTE_TABLE_CAP);
        if let Ok(mut q) = REMOTE_FAILS.lock() {
            q.clear();
        }
    }
}
