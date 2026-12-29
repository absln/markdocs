//! 链接目标的一句话预览，给状态栏用：网页只报域名（不联网抓标题），
//! 本地 `.md` 报前几行正文，文件夹报项数，图片报体积。
//!
//! 只在光标停在链接上时调用；结果按 href 缓存一帧，避免每帧重复读盘。

use std::io::BufRead;
use std::path::{Path, PathBuf};

use crate::*;

const MD_LINES: usize = 14;
const READ_LIMIT: u64 = 512 * 1024;

impl MarkDocs {
    pub(crate) fn link_target_info_cached(&mut self, href: &str) -> Option<String> {
        if let Some((cached, value)) = &self.link_info_cache {
            if cached == href {
                return if value.is_empty() {
                    None
                } else {
                    Some(value.clone())
                };
            }
        }
        let value = self.link_target_info(href).unwrap_or_default();
        self.link_info_cache = Some((href.to_string(), value.clone()));
        (!value.is_empty()).then_some(value)
    }

    fn link_target_info(&self, href: &str) -> Option<String> {
        let h = href.split('#').next().unwrap_or("").trim();
        if h.is_empty() {
            return Some("文档内锚点".to_string());
        }
        if h.starts_with("http://") || h.starts_with("https://") {
            let host = h.split("//").nth(1).and_then(|r| r.split('/').next())?;
            return Some(format!("网页 · {host}"));
        }
        if h.starts_with("mailto:") {
            return Some("邮件".to_string());
        }
        let p = self.resolve_link_path(h)?;
        let meta = std::fs::metadata(&p).ok()?;
        if meta.is_dir() {
            let n = std::fs::read_dir(&p).ok()?.take(500).count();
            return Some(format!("文件夹 · {n} 项"));
        }
        let kb = meta.len() as f64 / 1024.0;
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "md" || ext == "markdown" {
            let head = md_head(&p).unwrap_or_default();
            if head.is_empty() {
                return Some(format!("Markdown · {kb:.0} KB"));
            }
            return Some(format!("Markdown · {kb:.0} KB · {head}"));
        }
        if matches!(
            ext.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico"
        ) {
            let size = image_size(&p)
                .map(|(w, h)| format!(" · {w}×{h}"))
                .unwrap_or_default();
            return Some(format!("图片{size} · {kb:.0} KB"));
        }
        Some(format!("文件 · {kb:.0} KB"))
    }

    /// 相对链接按当前文档目录解析；绝对路径原样。`%20` 这类转义顺手还原。
    fn resolve_link_path(&self, href: &str) -> Option<PathBuf> {
        let decoded = percent_decode(href).replace('/', std::path::MAIN_SEPARATOR_STR);
        let raw = Path::new(&decoded);
        if raw.is_absolute() {
            return Some(raw.to_path_buf());
        }
        let base = self.path.as_ref()?.parent()?;
        Some(base.join(raw))
    }
}

/// 前 `MD_LINES` 行非空内容，压成一句给状态栏
fn md_head(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > READ_LIMIT {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut out = Vec::new();
    for line in std::io::BufReader::new(file).lines().take(MD_LINES * 3) {
        let line = line.ok()?;
        let t = line.trim();
        if t.is_empty() || t.starts_with("---") {
            continue;
        }
        // 去掉标题井号与列表记号，只留正文
        let t = t.trim_start_matches(['#', '>', '-', '*', ' ']).trim();
        if t.is_empty() {
            continue;
        }
        let piece: String = t.chars().take(40).collect();
        out.push(piece);
        if out.len() >= 2 {
            break;
        }
    }
    (!out.is_empty()).then(|| out.join(" / "))
}

/// PNG / GIF / BMP 的头几十字节就够拿宽高；JPEG 要扫段，这里不做。
fn image_size(path: &Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut head = [0u8; 32];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    if n >= 24 && head.starts_with(b"\x89PNG\r\n\x1a\n") && &head[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([head[16], head[17], head[18], head[19]]);
        let h = u32::from_be_bytes([head[20], head[21], head[22], head[23]]);
        return Some((w, h));
    }
    if n >= 10 && (head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a")) {
        let w = u16::from_le_bytes([head[6], head[7]]) as u32;
        let h = u16::from_le_bytes([head[8], head[9]]) as u32;
        return Some((w, h));
    }
    if n >= 26 && head.starts_with(b"BM") {
        let w = i32::from_le_bytes([head[18], head[19], head[20], head[21]]);
        let h = i32::from_le_bytes([head[22], head[23], head[24], head[25]]);
        return Some((w.unsigned_abs(), h.unsigned_abs()));
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(a), Some(b)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((a * 16 + b) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_escapes_round_trip() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
