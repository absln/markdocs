//! 图片：路径解析、文件头尺寸、解码。

use std::sync::{Arc, Mutex};

use gpui::RenderImage;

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
    let path = resolve_image_path(url, base_dir)?;
    let (w, h) = image::image_dimensions(&path).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let s = if scale > 0.0 { scale } else { 1.0 };
    Some((w as f32 / s, h as f32 / s))
}

/// 解码成 GPUI 能画的位图。
///
/// 注意 `RenderImage` 要的是 **BGRA**，而 `image` 解出来是 RGBA，
/// 得手动交换 R/B 通道 —— 漏了这一步整张图会红蓝互换。
pub(crate) fn load_image(
    url: &str,
    base_dir: Option<&std::path::Path>,
) -> Option<Arc<RenderImage>> {
    let path = resolve_image_path(url, base_dir)?;
    let bytes = std::fs::read(&path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let mut rgba = img.into_rgba8();
    // BGRA：每个像素四个字节，整体换一次 0/2 通道
    let (px, _) = rgba.as_chunks_mut::<4>();
    for p in px {
        p.swap(0, 2);
    }
    let frame = image::Frame::new(rgba);
    Some(Arc::new(RenderImage::new([frame])))
}
