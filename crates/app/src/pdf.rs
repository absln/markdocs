//! 「导出 PDF」：把整本书的打印版 HTML 交给系统里已有的 Chromium 内核浏览器，
//! 用 headless 的 `--print-to-pdf` 直接落成 `.pdf`。
//!
//! 为什么不是自研 PDF 引擎：中文排版要嵌 CJK 字体子集 + 处理分页和表格跨页，
//! 自研的代价远大于收益。Windows 上任一现代机器都带 Edge（Chromium），
//! 它的打印排版就是用户按 `Ctrl+P` 看到的那一套，产物一致；没有浏览器时才退回到
//! 「生成打印页 html，让用户自己打印」的旧行为。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 转换超时。一本几十章、几十张内嵌图的书在慢机器上也就十几秒，
/// 留到 2 分钟是为了不误杀，同时避免浏览器卡死把导出流程吊在那里。
const TIMEOUT: Duration = Duration::from_secs(120);

/// 找一个能跑 headless 打印的浏览器。`MARKDOCS_BROWSER` 可以直接指定 exe 路径。
pub fn find_browser() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MARKDOCS_BROWSER") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    let roots = [
        std::env::var("ProgramFiles(x86)").ok(),
        std::env::var("ProgramFiles").ok(),
        std::env::var("LOCALAPPDATA").ok(),
    ];
    for root in roots.into_iter().flatten() {
        let root = PathBuf::from(root);
        for tail in [
            "Microsoft/Edge/Application/msedge.exe",
            "Google/Chrome/Application/chrome.exe",
            "Chromium/Application/chrome.exe",
        ] {
            candidates.push(root.join(tail));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// 把一份 HTML 转成 PDF 写到 `out`。返回写出的字节数。
///
/// 失败时把原因讲清楚（没有浏览器 / 浏览器报错 / 产物不是 PDF），由调用方决定
/// 要不要退回「打印页 html」。
pub fn html_to_pdf(html: &[u8], out: &Path) -> Result<u64, String> {
    let browser = find_browser().ok_or_else(|| {
        "没找到 Edge / Chrome（可用 MARKDOCS_BROWSER 指定浏览器路径）".to_string()
    })?;

    let stamp = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let tmp = std::env::temp_dir();
    let html_path = tmp.join(format!("markdocs-pdf-{stamp}.html"));
    // 独立 profile：不碰用户正在用的浏览器会话，否则「Edge 已被占用」会让 headless 直接退出。
    let profile = tmp.join(format!("markdocs-pdf-{stamp}.profile"));
    std::fs::write(&html_path, html).map_err(|e| format!("写临时 HTML 失败：{e}"))?;

    if let Some(dir) = out.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::remove_file(out);

    let mut child = Command::new(&browser)
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-extensions")
        .arg("--no-pdf-header-footer")
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--print-to-pdf={}", out.display()))
        .arg(file_url(&html_path))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("启动浏览器失败：{e}"))?;

    let started = Instant::now();
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if started.elapsed() > TIMEOUT {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = std::fs::remove_file(&html_path);
                return Err(format!("等待浏览器失败：{e}"));
            }
        }
    }
    let _ = std::fs::remove_file(&html_path);
    let _ = std::fs::remove_dir_all(&profile);

    if timed_out {
        let _ = std::fs::remove_file(out);
        return Err("浏览器打印超时（文档过大或浏览器未正常退出）".to_string());
    }

    // headless 的退出码不可靠（有时写完文件仍然非 0），所以只认产物本身。
    let bytes = std::fs::read(out).map_err(|_| "浏览器没有输出 PDF".to_string())?;
    if bytes.len() < 5 || &bytes[..5] != b"%PDF-" {
        let _ = std::fs::remove_file(out);
        return Err("浏览器输出的不是有效 PDF".to_string());
    }
    Ok(bytes.len() as u64)
}

/// `C:\a b\x.html` → `file:///C:/a%20b/x.html`
fn file_url(path: &Path) -> String {
    let mut s = String::from("file:///");
    for ch in path.to_string_lossy().replace('\\', "/").chars() {
        match ch {
            ' ' => s.push_str("%20"),
            '#' => s.push_str("%23"),
            '?' => s.push_str("%3F"),
            _ => s.push(ch),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_url_escapes_space_and_hash() {
        let u = file_url(Path::new(r"C:\Users\a b\out#1.html"));
        assert_eq!(u, "file:///C:/Users/a%20b/out%231.html");
    }

    #[test]
    fn find_browser_respects_env_override() {
        // 指向一个真实存在的绝对路径（测试可执行文件自己），确认环境变量优先且不校验后缀
        let fake = std::env::current_exe().expect("找不到测试 exe 路径");
        // SAFETY: 单线程测试里设一次，之后不再并发读写环境
        unsafe { std::env::set_var("MARKDOCS_BROWSER", &fake) };
        let found = find_browser();
        unsafe { std::env::remove_var("MARKDOCS_BROWSER") };
        assert_eq!(found.as_deref(), Some(fake.as_path()));
    }
}
