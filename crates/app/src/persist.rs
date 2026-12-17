//! 纯文本键值持久化：最近打开、界面状态、会话。
//!
//! 没有 serde：手写 JSON 在路径含反斜杠/引号/中文时会转义出错，一处错就废掉整张表；
//! 「一行一条」解析失败最多丢一行。

use crate::theme::{fs, DARK_MODE, FONT_MAX, FONT_MIN};
use std::sync::atomic::Ordering;

/// 最近打开的条数上限
pub(crate) const RECENT_MAX: usize = 8;

/// 每帧最多解码几张图片。1 张是最稳的选择：位图解码是纯 CPU，一张 4K 照片
/// 也要十几毫秒，多张一起解就会掉帧；改成 2 以上只在「一屏小图很多」时才有收益。
pub(crate) const IMAGE_DECODE_PER_FRAME: u32 = 1;

/// 「最近打开」的存放位置：`%APPDATA%\MarkDocs\recent.txt`。
///
/// 用「一行一个绝对路径」而不是 JSON：这里没有 serde 依赖，路径里出现反斜杠、
/// 引号、中文时手写 JSON 要自己转义，一旦转义错就把整张列表读坏了；行格式不会错。
pub(crate) fn recent_file() -> Option<std::path::PathBuf> {
    // 单测/调试用：把列表指到别处，免得污染真实的那份
    if let Some(p) = std::env::var_os("MARKDOCS_RECENT_FILE") {
        return Some(std::path::PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))?;
    Some(base.join("MarkDocs").join("recent.txt"))
}

pub(crate) fn recent_load() -> Vec<std::path::PathBuf> {
    let Some(p) = recent_file() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(p) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(std::path::PathBuf::from)
        // 文件被删/改名后就不该继续占着位置
        .filter(|p| p.is_file())
        .take(RECENT_MAX)
        .collect()
}

pub(crate) fn recent_save(list: &[std::path::PathBuf]) {
    let Some(p) = recent_file() else {
        return;
    };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let body: String = list
        .iter()
        .map(|p| format!("{}\n", p.display()))
        .collect();
    let _ = std::fs::write(p, body);
}

/// 把刚打开/保存过的文件挪到列表最前面（去重、截断），并落盘。
pub(crate) fn recent_touch(list: &mut Vec<std::path::PathBuf>, path: &std::path::Path) -> bool {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // Windows 的 canonicalize 会返回 `\\?\D:\…` 这种扩展前缀，界面上很难看，剥掉
    let abs = match abs.to_string_lossy().strip_prefix(r"\\?\") {
        Some(plain) => std::path::PathBuf::from(plain),
        None => abs,
    };
    let before = list.clone();
    list.retain(|p| p != &abs);
    list.insert(0, abs);
    list.truncate(RECENT_MAX);
    if list != &before {
        recent_save(list);
        true
    } else {
        false
    }
}

/// 界面状态（主题 + 字号）的存放位置：`%APPDATA%\MarkDocs\ui.txt`。
/// 和最近列表一样用「key=value 一行一个」，不引 serde。
pub(crate) fn ui_file() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("MARKDOCS_UI_FILE") {
        return Some(std::path::PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))?;
    Some(base.join("MarkDocs").join("ui.txt"))
}

pub(crate) fn ui_load() -> (Option<bool>, Option<f32>) {
    let mut dark = None;
    let mut font = None;
    let Some(p) = ui_file() else {
        return (dark, font);
    };
    let Ok(text) = std::fs::read_to_string(p) else {
        return (dark, font);
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "dark" => dark = Some(v.trim() == "1"),
            "font" => font = v.trim().parse::<f32>().ok().map(|f| f.clamp(FONT_MIN, FONT_MAX)),
            _ => {}
        }
    }
    (dark, font)
}

pub(crate) fn ui_save() {
    let Some(p) = ui_file() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let body = format!(
        "dark={}\nfont={}\n",
        u8::from(DARK_MODE.load(Ordering::Relaxed)),
        fs()
    );
    let _ = std::fs::write(p, body);
}

// ---------------------------------------------------------------- 单实例与文件关联

/// 第二个实例把「要打开的文件」发到这个回环端口，然后自己退出。
///
/// 用 TCP 而不是命名管道：`std` 里没有 `CreateNamedPipeW`，为这一件事拉
/// `windows-sys` 不值得；回环连接在本机是微秒级，足够传一行一个路径。
pub(crate) const INSTANCE_PORT: u16 = 47_823;

/// 文件关联在注册表里的 ProgID。用独立 ProgID 而不是直接改 `.md` 的
/// `shell\open\command`，卸载时才能干净地还原（用户原来可能关联给别的编辑器）。
pub(crate) const PROG_ID: &str = "MarkDocs.md";


/// 会话文件：上次退出时开着哪些标签。
pub(crate) fn session_file() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("MARKDOCS_SESSION_FILE") {
        return Some(std::path::PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from)?;
    Some(base.join("MarkDocs").join("session.txt"))
}

/// 读出上次的标签列表与活动格；不存在的文件在这里就丢掉。
pub(crate) fn session_load() -> (Vec<std::path::PathBuf>, usize) {
    let Some(p) = session_file() else {
        return (Vec::new(), 0);
    };
    let Ok(text) = std::fs::read_to_string(p) else {
        return (Vec::new(), 0);
    };
    let mut active = 0usize;
    let mut files = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(v) = line.strip_prefix("active=") {
            active = v.parse().unwrap_or(0);
        } else {
            let p = std::path::PathBuf::from(line);
            if p.is_file() {
                files.push(p);
            }
        }
    }
    (files, active)
}

pub(crate) fn session_save(files: &[std::path::PathBuf], active: usize) {
    let Some(p) = session_file() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut body = format!("active={active}\n");
    for f in files {
        body.push_str(&format!("{}\n", f.display()));
    }
    let _ = std::fs::write(p, body);
}
