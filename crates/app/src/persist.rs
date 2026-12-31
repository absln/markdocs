//! 纯文本键值持久化：最近打开、界面状态、会话。
//!
//! 没有 serde：手写 JSON 在路径含反斜杠/引号/中文时会转义出错，一处错就废掉整张表；
//! 「一行一条」解析失败最多丢一行。

use crate::theme::{
    DARK_MODE, FONT_MAX, FONT_MIN, LINE_RATIO_MAX, LINE_RATIO_MIN, fs, line_ratio, markup_always,
};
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
    let body: String = list.iter().map(|p| format!("{}\n", p.display())).collect();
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

/// 左栏开关：`ui.txt` 的 `nav=`。
///
/// 放静态里是因为 `ui_save()` 是个自由函数，拿不到 `MarkDocs` 的字段；
/// 而它属于「窗口布局」，用户收起一次就该记一辈子，不必再点开。
static NAV_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// 左栏当前停在哪个标签页（`ui.txt` 的 `navpane=0/1`）：0 = 项目，1 = 大纲。
/// 项目树和篇内大纲现在共用一栏、用标签页切换，所以这既是「看哪个」也是布局记忆。
static NAV_PANE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub(crate) fn nav_pane() -> u8 {
    NAV_PANE.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn set_nav_pane(pane: u8) {
    NAV_PANE.store(pane.min(1), std::sync::atomic::Ordering::Relaxed);
}

// 三个写作模式（`ui.txt` 的 `focus=` / `typewriter=` / `zen=`）。
// 和其他界面状态一样放全局原子：切换时不用穿过整棵视图树，渲染那边直接问。
static FOCUS_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TYPEWRITER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ZEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn focus_mode() -> bool {
    FOCUS_MODE.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn set_focus_mode(on: bool) {
    FOCUS_MODE.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn typewriter() -> bool {
    TYPEWRITER.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn set_typewriter(on: bool) {
    TYPEWRITER.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn zen() -> bool {
    ZEN.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn set_zen(on: bool) {
    ZEN.store(on, std::sync::atomic::Ordering::Relaxed);
}

static HEADING_NUMBERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 标题自动编号（纯显示层，不写进 `.md`）
pub(crate) fn heading_numbers() -> bool {
    HEADING_NUMBERS.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn set_heading_numbers(on: bool) {
    HEADING_NUMBERS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn nav_open() -> bool {
    NAV_OPEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// 左侧面板宽度（逻辑像素，放大 100 倍存整数）。拖分隔条改它，落盘 `ui.txt` 的 `navw=`。
static NAV_W: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(220 * 100);

/// 拖拽下限 / 上限：再窄放不下文件名，再宽正文就没地方了
pub(crate) const NAV_W_MIN: f32 = 150.0;
pub(crate) const NAV_W_MAX: f32 = 480.0;

pub(crate) fn nav_w() -> f32 {
    NAV_W.load(std::sync::atomic::Ordering::Relaxed) as f32 / 100.0
}

pub(crate) fn set_nav_w(w: f32) {
    let w = w.clamp(NAV_W_MIN, NAV_W_MAX);
    NAV_W.store(
        (w * 100.0).round() as u32,
        std::sync::atomic::Ordering::Relaxed,
    );
}

pub(crate) fn set_nav_open(open: bool) {
    NAV_OPEN.store(open, std::sync::atomic::Ordering::Relaxed);
}

/// 主窗几何：`ui.txt` 的 `win=x,y,w,h,max`（逻辑像素）。启动时按当前显示器校验后恢复。
pub(crate) type WindowGeometry = (f32, f32, f32, f32, bool);

fn parse_window_geometry(text: &str) -> Option<WindowGeometry> {
    let mut it = text.split(',');
    let mut next = || it.next()?.trim().parse::<f32>().ok();
    let x = next()?;
    let y = next()?;
    let width = next()?;
    let height = next()?;
    let maximized = it.next()?.trim() == "1";
    valid_geometry(x, y, width, height).then_some((x, y, width, height, maximized))
}

fn valid_geometry(x: f32, y: f32, width: f32, height: f32) -> bool {
    x.is_finite()
        && y.is_finite()
        && width.is_finite()
        && height.is_finite()
        && width > 0.0
        && height > 0.0
}

pub(crate) fn format_window_geometry((x, y, w, h, m): WindowGeometry) -> String {
    format!("{x:.0},{y:.0},{w:.0},{h:.0},{}", u8::from(m))
}

/// `ui_save()` 是自由函数，拿不到 window，几何先寄存在这里等它写出。
static WINDOW_GEOMETRY: std::sync::Mutex<Option<WindowGeometry>> = std::sync::Mutex::new(None);

pub(crate) fn set_window_geometry(geometry: Option<WindowGeometry>) {
    if let Ok(mut slot) = WINDOW_GEOMETRY.lock() {
        if geometry.is_some() {
            *slot = geometry;
        }
    }
}

pub(crate) fn window_geometry() -> Option<WindowGeometry> {
    WINDOW_GEOMETRY.lock().ok().and_then(|slot| *slot)
}

/// 从窗口读出几何（最大化时取还原尺寸，正好是下次 `WindowBounds::Maximized` 要的形状）
pub(crate) fn remember_window(window: &gpui::Window) {
    let bounds = window.window_bounds();
    let maximized = matches!(bounds, gpui::WindowBounds::Maximized(_));
    let bounds = bounds.get_bounds();
    let (x, y, w, h) = (
        bounds.origin.x.as_f32(),
        bounds.origin.y.as_f32(),
        bounds.size.width.as_f32(),
        bounds.size.height.as_f32(),
    );
    if valid_geometry(x, y, w, h) {
        set_window_geometry(Some((x, y, w, h, maximized)));
    }
}

/// 默认主窗几何：1100×720 居中（与 DbGlass 一致），首次启动按最大化打开
pub(crate) fn default_window_bounds(cx: &gpui::App) -> gpui::Bounds<gpui::Pixels> {
    gpui::Bounds::centered(None, gpui::size(gpui::px(1100.0), gpui::px(720.0)), cx)
}

/// 启动时的窗口位置：存过且仍在某块显示器可见区内就还原（含所在显示器 id），否则最大化。
pub(crate) fn startup_window_bounds(
    saved: Option<WindowGeometry>,
    cx: &gpui::App,
) -> (gpui::WindowBounds, Option<gpui::DisplayId>) {
    let displays: Vec<(gpui::DisplayId, gpui::Bounds<gpui::Pixels>)> = cx
        .displays()
        .into_iter()
        .map(|d| (d.id(), d.visible_bounds()))
        .collect();
    match saved.and_then(|g| restored_window_bounds(g, &displays)) {
        Some((bounds, display_id)) => (bounds, Some(display_id)),
        None => (
            gpui::WindowBounds::Maximized(default_window_bounds(cx)),
            None,
        ),
    }
}

/// 至少要有这么多落在同一块屏上，窗口才抓得到（照 DbGlass 的阈值）
const MIN_VISIBLE_WIDTH: f32 = 120.0;
const MIN_VISIBLE_HEIGHT: f32 = 48.0;

/// 校验存下来的几何：取可见重叠最大的那块屏；窗口中心必须在它上面（后端按中心摆放窗口）。
pub(crate) fn restored_window_bounds(
    (x, y, width, height, maximized): WindowGeometry,
    displays: &[(gpui::DisplayId, gpui::Bounds<gpui::Pixels>)],
) -> Option<(gpui::WindowBounds, gpui::DisplayId)> {
    if !valid_geometry(x, y, width, height) {
        return None;
    }
    let bounds = gpui::Bounds {
        origin: gpui::point(gpui::px(x), gpui::px(y)),
        size: gpui::size(gpui::px(width), gpui::px(height)),
    };
    let center = bounds.center();
    let mut best: Option<(gpui::DisplayId, f32)> = None;
    for (id, visible_area) in displays {
        let visible = bounds.intersect(visible_area);
        let (w, h) = (visible.size.width.as_f32(), visible.size.height.as_f32());
        if w < MIN_VISIBLE_WIDTH || h < MIN_VISIBLE_HEIGHT || !visible_area.contains(&center) {
            continue;
        }
        if best.is_none_or(|(_, area)| w * h > area) {
            best = Some((*id, w * h));
        }
    }
    let (display_id, _) = best?;
    let window_bounds = if maximized {
        gpui::WindowBounds::Maximized(bounds)
    } else {
        gpui::WindowBounds::Windowed(bounds)
    };
    Some((window_bounds, display_id))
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

pub(crate) fn ui_load() -> UiPrefs {
    let Some(path) = ui_file() else {
        return UiPrefs::default();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return UiPrefs::default();
    };
    ui_parse(&text)
}

/// `key=value` 一行一条的解析。缺哪个键就是 `None`，由调用方决定默认值。
///
/// 单独拆出来是为了能单测：`ui_load` 要读真实文件，而测试里改
/// `MARKDOCS_UI_FILE` 是进程级全局的，和别的测试并行跑会互相踩。
pub(crate) fn ui_parse(text: &str) -> UiPrefs {
    let mut p = UiPrefs::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "dark" => p.dark = Some(v == "1"),
            // 主题偏好三项：`system` / `light` / `dark`（老文件只有 `dark=0/1`）
            "mode" if !v.is_empty() => p.theme_mode = Some(v.to_string()),
            "font" => {
                p.font = v.parse::<f32>().ok().map(|f| f.clamp(FONT_MIN, FONT_MAX));
            }
            "ratio" => {
                p.ratio = v
                    .parse::<f32>()
                    .ok()
                    .map(|r| r.clamp(LINE_RATIO_MIN, LINE_RATIO_MAX));
            }
            "markup" => p.markup_always = Some(v == "1"),
            "theme" if !v.is_empty() && v != "内置" => p.theme = Some(v.to_string()),
            "lang" if !v.is_empty() => p.lang = Some(v.to_string()),
            // 更新源偏好：`auto` / `cnb` / `github`（见 `update::manifest_urls`）
            "source" if !v.is_empty() => p.update_source = Some(v.to_string()),
            // 用户点过「跳过本版」的版本号；空值等于没跳过
            "skip" if !v.is_empty() => p.skip_update = Some(v.to_string()),
            // 左栏开关与页签；老文件没有这两项，按「开 / 项目页」算
            "nav" => p.nav_open = Some(v == "1"),
            "navw" => {
                p.nav_w = v.parse::<f32>().ok().map(|w| w.clamp(NAV_W_MIN, NAV_W_MAX));
            }
            "navpane" => p.nav_pane = Some(v.parse::<u8>().unwrap_or(0).min(1)),
            "win" => p.window = parse_window_geometry(v),
            // 启动自动检查更新
            "update" => p.auto_update = Some(v == "1"),
            // 写作模式（专注 / 打字机 / 禅）
            "focus" => p.focus = Some(v == "1"),
            "typewriter" => p.typewriter = Some(v == "1"),
            "zen" => p.zen = Some(v == "1"),
            "headnum" => p.heading_numbers = Some(v == "1"),
            _ => {}
        }
    }
    p
}

/// 从 `ui.txt` 读出来的界面偏好。缺哪个就是 `None`，由调用方决定要不要退回默认值。
#[derive(Default)]
pub(crate) struct UiPrefs {
    pub(crate) dark: Option<bool>,
    /// 主题偏好：`system` / `light` / `dark`；`None` = 老文件，按 `dark` 推
    pub(crate) theme_mode: Option<String>,
    pub(crate) font: Option<f32>,
    pub(crate) ratio: Option<f32>,
    pub(crate) markup_always: Option<bool>,
    /// 外置主题名（`%APPDATA%\MarkDocs\themes\<name>.jsonc`）；`None` = 内置配色
    pub(crate) theme: Option<String>,
    /// 语言 id：`zh` / `en` / `langs\<id>.jsonc`；`None` = 中文
    pub(crate) lang: Option<String>,
    /// 更新源偏好：`cnb` / `github`；`None` 或老文件里的 `auto` 都按 CNB 优先处理
    pub(crate) update_source: Option<String>,
    /// 用户点过「跳过本版」的版本号；`None` = 没跳过
    pub(crate) skip_update: Option<String>,
    /// 项目导航是否展开；`None` = 老文件，按展开算
    pub(crate) nav_open: Option<bool>,
    /// 项目导航宽度；`None` = 老文件，按默认 220
    pub(crate) nav_w: Option<f32>,
    /// 左栏停在哪个标签页：0 = 项目，1 = 大纲；`None` = 老文件，按项目算
    pub(crate) nav_pane: Option<u8>,
    /// 启动时自动检查更新；`None` = 不自动查
    pub(crate) auto_update: Option<bool>,
    /// 专注模式；`None` = 关
    pub(crate) focus: Option<bool>,
    /// 打字机模式；`None` = 关
    pub(crate) typewriter: Option<bool>,
    /// 禅模式；`None` = 关
    pub(crate) zen: Option<bool>,
    /// 标题自动编号；`None` = 关
    pub(crate) heading_numbers: Option<bool>,
    /// 主窗几何；`None` = 首启或老文件，居中开窗
    pub(crate) window: Option<WindowGeometry>,
}

pub(crate) fn ui_save() {
    let Some(p) = ui_file() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, layout_line());
}

/// `ui.txt` 的整份正文。
///
/// 一次写全：`update=` / `nav=` 这些都在这里出。这一份是整文件覆盖，
/// 别处不要再单独改文件里的某一行——否则谁后写谁把别人的键抹掉。
pub(crate) fn layout_line() -> String {
    let win = window_geometry()
        .map(format_window_geometry)
        .unwrap_or_default();
    format!(
        "dark={}\nmode={}\nfont={}\nratio={:.2}\nmarkup={}\ntheme={}\nlang={}\nsource={}\nskip={}\nupdate={}\nnav={}\nnavw={:.0}\nnavpane={}\nfocus={}\ntypewriter={}\nzen={}\nheadnum={}\nwin={}\n",
        u8::from(DARK_MODE.load(Ordering::Relaxed)),
        crate::theme::mode().as_str(),
        fs(),
        line_ratio(),
        u8::from(markup_always()),
        crate::theme_file::active_name().unwrap_or_else(|| "内置".to_string()),
        crate::i18n::current(),
        crate::update::source_pref(),
        crate::update::skip_version().unwrap_or_default(),
        u8::from(crate::update::auto_check_setting().unwrap_or(false)),
        u8::from(nav_open()),
        nav_w(),
        nav_pane(),
        u8::from(focus_mode()),
        u8::from(typewriter()),
        u8::from(zen()),
        u8::from(heading_numbers()),
        win,
    )
}

// ---------------------------------------------------------------- 单实例与文件关联

/// 第二个实例把「要打开的文件」发到这个回环端口，然后自己退出。
///
/// 用 TCP 而不是命名管道：`std` 里没有 `CreateNamedPipeW`，为这一件事拉
/// `windows-sys` 不值得；回环连接在本机是微秒级，足够传一行一个路径。
pub(crate) const INSTANCE_PORT: u16 = 47_823;

/// 单实例回环端口。默认用 `INSTANCE_PORT`；`MARKDOCS_INSTANCE_PORT` 可以改，
/// 方便同一个工作副本 / 另一个 worktree 同时跑实例互不转发（调试、截图用）。
pub(crate) fn instance_port() -> u16 {
    std::env::var("MARKDOCS_INSTANCE_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|p| *p != 0)
        .unwrap_or(INSTANCE_PORT)
}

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
    session_read(&p)
}

pub(crate) fn session_save(files: &[std::path::PathBuf], active: usize) {
    let Some(p) = session_file() else { return };
    session_write(&p, files, active);
}

/// 读会话文件（供全局会话与按项目会话共用）
pub(crate) fn session_read(path: &std::path::Path) -> (Vec<std::path::PathBuf>, usize) {
    let Ok(text) = std::fs::read_to_string(path) else {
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

/// 写会话文件（供全局会话与按项目会话共用）
pub(crate) fn session_write(path: &std::path::Path, files: &[std::path::PathBuf], active: usize) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut body = format!("active={active}\n");
    for f in files {
        body.push_str(&format!("{}\n", f.display()));
    }
    let _ = std::fs::write(path, body);
}

/// 按项目保存现场：`%APPDATA%\MarkDocs\projects\<哈希>.txt`。
///
/// 为什么按项目分开：同时写两本书的人，全局 session 只能记住最近那一本的标签；
/// 按项目各存一份，下次双击某一章打开，整本书当时开着的标签就能一起回来。
/// 存应用数据目录而不是笔记目录——笔记目录里只留用户自己的文件。
pub(crate) fn project_session_file(root: &std::path::Path) -> Option<std::path::PathBuf> {
    let base = if let Some(p) = std::env::var_os("MARKDOCS_SESSION_DIR") {
        std::path::PathBuf::from(p)
    } else {
        std::env::var_os("APPDATA")
            .map(std::path::PathBuf::from)?
            .join("MarkDocs")
            .join("projects")
    };
    Some(base.join(format!("{:016x}.txt", path_hash(root))))
}

/// 路径哈希（FNV-1a 64）：只用来给会话文件起名，不做安全用途。
pub(crate) fn path_hash(p: &std::path::Path) -> u64 {
    let s = {
        let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let s = abs.to_string_lossy().to_string();
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_lowercase()
    };
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub(crate) fn project_session_load(root: &std::path::Path) -> (Vec<std::path::PathBuf>, usize) {
    let Some(p) = project_session_file(root) else {
        return (Vec::new(), 0);
    };
    session_read(&p)
}

pub(crate) fn project_session_save(
    root: &std::path::Path,
    files: &[std::path::PathBuf],
    active: usize,
) {
    let Some(p) = project_session_file(root) else {
        return;
    };
    session_write(&p, files, active);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_file_roundtrip_keeps_only_existing_files() {
        let d = std::env::temp_dir().join(format!("markdocs-sess-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let a = d.join("a.md");
        let b = d.join("b.md");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let f = d.join("session.txt");
        session_write(&f, &[a.clone(), b.clone(), d.join("missing.md")], 1);
        let (files, active) = session_read(&f);
        assert_eq!(files, vec![a.clone(), b]);
        assert_eq!(active, 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 布局两件（左栏开关 + 页签）与启动自动检查要能从 `ui.txt` 里读回来：
    /// 这是「用户收起一次，下次启动还是收着」的唯一依据。
    #[test]
    fn ui_parses_layout_flags() {
        let p = ui_parse("dark=1\nfont=18\nnav=0\nupdate=1\nnavpane=1\n");
        assert_eq!(p.nav_open, Some(false));
        assert_eq!(p.nav_pane, Some(1));
        assert_eq!(p.auto_update, Some(true));
        assert_eq!(p.font, Some(18.0));

        // 老文件没有这两项：都是 None，调用方退回「开着 / 不自动查」
        let p = ui_parse("dark=0\nfont=17\n");
        assert_eq!(p.nav_open, None);
        assert_eq!(p.auto_update, None);

        // 显式关掉也要能读出来（`0` 不能被当成「没有这个键」）
        let p = ui_parse("nav=0\n");
        assert_eq!(p.nav_open, Some(false));
    }

    /// 落盘那一行必须真的写进去：`nav` / `update` 一个都不能漏。
    #[test]
    fn ui_save_line_carries_layout_flags() {
        set_nav_open(false);
        let body = layout_line();
        assert!(body.contains("\nnav=0"), "{body}");
        assert!(body.contains("update="), "{body}");
        set_nav_open(true);
    }

    fn display(x: f32, y: f32, width: f32, height: f32) -> gpui::Bounds<gpui::Pixels> {
        gpui::Bounds {
            origin: gpui::point(gpui::px(x), gpui::px(y)),
            size: gpui::size(gpui::px(width), gpui::px(height)),
        }
    }

    #[test]
    fn window_geometry_roundtrips_through_ui_line() {
        set_window_geometry(Some((120.0, 80.0, 1000.0, 700.0, true)));
        let body = layout_line();
        assert!(body.contains("\nwin=120,80,1000,700,1"), "{body}");
        assert_eq!(
            ui_parse(&body).window,
            Some((120.0, 80.0, 1000.0, 700.0, true))
        );
        set_window_geometry(None);
    }

    #[test]
    fn restores_on_the_display_it_was_captured_on() {
        let primary = gpui::DisplayId::new(1);
        let secondary = gpui::DisplayId::new(2);
        let displays = [
            (primary, display(0.0, 0.0, 1920.0, 1080.0)),
            (secondary, display(-2560.0, 0.0, 2560.0, 1440.0)),
        ];
        let (bounds, id) =
            restored_window_bounds((120.0, 80.0, 1000.0, 700.0, false), &displays).unwrap();
        assert_eq!(id, primary);
        assert!(matches!(bounds, gpui::WindowBounds::Windowed(_)));

        let (_, id) =
            restored_window_bounds((-2400.0, 100.0, 1600.0, 900.0, true), &displays).unwrap();
        assert_eq!(id, secondary);
    }

    #[test]
    fn falls_back_when_geometry_is_off_screen_or_invalid() {
        let displays = [(gpui::DisplayId::new(1), display(0.0, 0.0, 1920.0, 1080.0))];
        // 记下的那块屏已经拔掉
        assert!(restored_window_bounds((3000.0, 100.0, 1200.0, 800.0, true), &displays).is_none());
        // 只余 100px 宽可见，抓不住
        assert!(
            restored_window_bounds((-1100.0, 100.0, 1200.0, 800.0, false), &displays).is_none()
        );
        // 尺寸不合法
        for bad in [
            (0.0, 0.0, 0.0, 700.0, false),
            (0.0, 0.0, 1000.0, -10.0, false),
            (f32::NAN, 0.0, 1000.0, 700.0, false),
        ] {
            assert!(restored_window_bounds(bad, &displays).is_none());
        }
    }

    #[test]
    fn path_hash_is_stable_and_case_insensitive() {
        let a = std::path::Path::new("D:/Books/Demo");
        let b = std::path::Path::new("d:/books/demo");
        assert_eq!(path_hash(a), path_hash(b));
        assert_ne!(
            path_hash(a),
            path_hash(std::path::Path::new("D:/Books/Other"))
        );
    }
}
