//! 自更新：查版本 → 下载 → 校验 sha256 → 交给 helper 替换 exe → 重启恢复标签。
//!
//! 设计口径（都是踩过或想清楚了才定的）：
//! - **清单就是本仓的 `Cargo.toml`**（raw 地址，5s 超时）。多一套 JSON 清单就多一处会忘同步
//!   的地方；版本号本来就这一个真源。
//! - **所有网络动作都在后台线程**，界面只在状态栏看进度。HTTP 是阻塞的，放渲染线程上点一下
//!   「检查更新」就能把窗口卡住十几秒。
//! - **校验不过绝不装**：sha256 取自发布页的 `<zip>.sha256`，对不上就删包、报错、保持旧版本。
//! - **自己不替换自己**：Windows 上正在运行的 exe 不能覆盖，所以生成一个 PowerShell helper，
//!   等本进程退出后解压覆盖再重启。
//! - **有脏标签拒绝安装**：更新会重启进程，未保存的改动丢了就是数据事故，宁可拒绝。

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// 清单源⓪：CNB 镜像（`cnb.cool/absln/markdocs`）默认分支根上的 `latest.json`。CNB 只做仓库
/// 同步，所以这份与 GitHub 那份同内容（资产地址仍指回 GitHub Releases），走腾讯云 CDN，
/// 国内很少超时，所以排在最前面。
///
/// 别换成 `api.cnb.cool/.../-/git/raw/...`：那个域对匿名请求返回 401，
/// `cnb.cool/<repo>/-/git/raw/<branch>/` 才是匿名可读的。
pub const CNB_MANIFEST: &str = "https://cnb.cool/absln/markdocs/-/git/raw/master/latest.json";
/// 清单源②：GitHub REST API 的「最新 release」。这是 GitHub 侧唯一稳定可达的域名，
/// 缺点是有 60 次/小时的匿名配额，正常一天查几次完全够。
pub const API_MANIFEST: &str = "https://api.github.com/repos/absln/markdocs/releases/latest";
/// 清单源③：release 里挂的静态 `latest.json`（普通重定向到资产，不耗 API 配额）
pub const DEFAULT_MANIFEST: &str =
    "https://github.com/absln/markdocs/releases/latest/download/latest.json";
/// 清单源④：jsDelivr 的仓库 CDN（读的是默认分支上的 `latest.json`）
pub const JSDELIVR_MANIFEST: &str = "https://cdn.jsdelivr.net/gh/absln/markdocs@master/latest.json";
/// 清单源⑤：仓库根 `Cargo.toml`（版本真源，只给版本号，包地址回落到模板）
pub const CARGO_MANIFEST: &str =
    "https://raw.githubusercontent.com/absln/markdocs/master/Cargo.toml";

/// 本机要下载哪个包：资产名里带这个子串的那份就是它。
/// 发布流水线按同样的这串出包（`-Platform win64` / `mac-arm64` 这种），两边必须一致。
pub const PLATFORM: &str = if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    "win64"
} else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
    "win64-arm64"
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    "linux-x64"
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    "linux-arm64"
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "mac-arm64"
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    "mac-x64"
} else {
    // 其余平台暂不发布：给一个不会命中任何资产的名字，检查更新时就报「没有这个平台的包」
    "unsupported"
};

/// 是不是一份可安装的归档（`.zip` / `.tar.gz`）。清单里挑不到本平台那一份时的兜底。
fn is_archive(name: &str) -> bool {
    name.ends_with(".zip") || name.ends_with(".tar.gz")
}

/// 资产名是否属于本机这一份：`PLATFORM` 之后必须紧跟扩展名。
/// `win64` 不能把 `win64-arm64` 也认走——这正是加 arm64 之后最容易踩的坑。
fn asset_is_for_this_platform(name: &str) -> bool {
    match name.find(PLATFORM) {
        Some(i) => {
            let rest = &name[i + PLATFORM.len()..];
            rest.starts_with(".zip") || rest.starts_with(".tar.gz")
        }
        None => false,
    }
}

/// 清单请求超时：一个源 5s 没回话就换下一个，四个源最坏 20s，界面只在状态栏转圈
const MANIFEST_TIMEOUT_MS: i32 = 5000;
/// 安装包超时：十几兆的包在慢网下也得给足时间
const PACKAGE_TIMEOUT_MS: i32 = 120_000;

/// 当前编译进二进制的版本号
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Checking,
    /// 查过了，线上最新的就是手上这一版（「关于」页要能说这句话，不能假装没查过）
    UpToDate {
        ver: String,
    },
    Downloading {
        ver: String,
    },
    Ready {
        ver: String,
        zip: PathBuf,
    },
    Failed {
        msg: String,
    },
}

impl Phase {
    /// 有新版本等着装：标题栏 `⚙` 上的小圆点只认这一种状态。
    ///
    /// 不含 `Downloading`：包还没校验完，「有新版本」这句话这时还说不准。
    pub fn is_available(&self) -> bool {
        matches!(self, Phase::Ready { .. })
    }

    /// 正在查 / 正在下：这期间「检查更新」按钮不能再点。
    pub fn is_busy(&self) -> bool {
        matches!(self, Phase::Checking | Phase::Downloading { .. })
    }
}

static PHASE: Mutex<Phase> = Mutex::new(Phase::Idle);
/// 给状态栏的一次性消息（后台线程写，界面轮询取）
static MSG: Mutex<Option<String>> = Mutex::new(None);
/// 下载进度 `(已收字节, 总字节)`。总字节取自 `Content-Length`，没有就是 `None`。
///
/// 单独放一个全局而不是塞进 `Phase::Downloading`：进度每 64KB 变一次，
/// 塞进 `Phase` 会让每个读 `phase()` 的地方跟着 `clone()` 字符串，白费分配。
static PROGRESS: Mutex<(u64, Option<u64>)> = Mutex::new((0, None));

pub fn phase() -> Phase {
    PHASE.lock().map(|p| p.clone()).unwrap_or(Phase::Idle)
}

/// 回到「没查过」：跳过本版、装完更新之后清场，别让标题栏的小圆点一直挂着
pub fn reset_phase() {
    set_phase(Phase::Idle);
    set_progress(0, None);
}

/// 当前下载到哪儿了：`(已收字节, 总字节)`。没在下载时是 `(0, None)`。
pub fn progress() -> (u64, Option<u64>) {
    PROGRESS.lock().map(|g| *g).unwrap_or((0, None))
}

fn set_progress(done: u64, total: Option<u64>) {
    if let Ok(mut g) = PROGRESS.lock() {
        *g = (done, total);
    }
}

fn set_phase(p: Phase) {
    if let Ok(mut g) = PHASE.lock() {
        *g = p;
    }
}

/// 后台线程丢一句话给界面，界面下一次轮询显示到状态栏
pub fn say(msg: impl Into<String>) {
    if let Ok(mut m) = MSG.lock() {
        *m = Some(msg.into());
    }
}

/// 取走待显示的文案
pub fn take_message() -> Option<String> {
    MSG.lock().ok().and_then(|mut m| m.take())
}

/// 用户在「设置 → 更新」里选的源：`auto` / `cnb` / `github`。
///
/// 只影响**顺序**，不影响集合：排在后面的源仍然兜底，所以选了 GitHub 也不会在
/// github 不通时彻底查不到更新。启动时从 `ui.txt` 的 `source=` 读回这个值。
static SOURCE_PREF: Mutex<String> = Mutex::new(String::new());

/// 记住用户选的源（`auto` / `cnb` / `github`，别的值一律当 `auto`；老文件里的 `gitee` 也归到 `auto`）
pub fn set_source_pref(value: &str) {
    let v = match value {
        "github" | "cnb" | "auto" => value,
        _ => "auto",
    };
    if let Ok(mut g) = SOURCE_PREF.lock() {
        *g = v.to_string();
    }
}

/// 当前生效的源偏好；没设过就是 `auto`
pub fn source_pref() -> String {
    SOURCE_PREF
        .lock()
        .map(|g| g.clone())
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "auto".to_string())
}

/// 用户点过「跳过本版」的那个版本；存在 `ui.txt` 的 `skip=`，重启后仍跳过。
///
/// 只是「别再拿这一版来烦我」，不是黑名单：装了更新、或手动取消跳过就清掉。
static SKIP_VERSION: Mutex<String> = Mutex::new(String::new());

pub fn set_skip_version(v: Option<&str>) {
    if let Ok(mut g) = SKIP_VERSION.lock() {
        *g = v
            .unwrap_or_default()
            .trim()
            .trim_start_matches('v')
            .to_string();
    }
}

pub fn skip_version() -> Option<String> {
    SKIP_VERSION
        .lock()
        .ok()
        .map(|g| g.clone())
        .filter(|v| !v.is_empty())
}

/// 本次要依次尝试的清单地址。
///
/// 顺序是有讲究的：`MARKDOCS_UPDATE_URL` 一旦显式给了就只认它（演练 / 内网镜像不能被
/// 线上源抢跑），否则按可达性从高到低排。
///
/// 来源只有两家：CNB 镜像（腾讯云 CDN，国内几乎不超时）与 GitHub 的几条路。
/// Gitee 侧不建仓库了，相关地址已经从代码里清掉。
///
/// 镜像落后不再是威胁：`fetch_manifest` 取的是「问到的最新的那一份」，CNB 说 0.2.9 而
/// GitHub 说 0.2.10 时，后面的源会把版本顶上去。
pub fn manifest_urls() -> Vec<String> {
    if let Ok(custom) = std::env::var("MARKDOCS_UPDATE_URL") {
        if !custom.trim().is_empty() {
            return vec![custom];
        }
    }
    // 选中哪条就把它提到最前，其余按可达性兜底；`auto` 与 `cnb` 都是 CNB 打头。
    let mut out = Vec::with_capacity(5);
    match source_pref().as_str() {
        "github" => {
            out.push(API_MANIFEST.to_string());
            out.push(DEFAULT_MANIFEST.to_string());
            out.push(JSDELIVR_MANIFEST.to_string());
            out.push(CARGO_MANIFEST.to_string());
            out.push(CNB_MANIFEST.to_string());
        }
        // `auto` 与 `cnb`
        _ => {
            out.push(CNB_MANIFEST.to_string());
            out.push(API_MANIFEST.to_string());
            out.push(DEFAULT_MANIFEST.to_string());
            out.push(JSDELIVR_MANIFEST.to_string());
            out.push(CARGO_MANIFEST.to_string());
        }
    }
    out
}

/// 从清单文本里抽一个 `"key": "value"` 字符串（不引 JSON 库：这几个源的结构固定，
/// 手写扫描足够，也省掉 serde 依赖链）
fn json_str(text: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let mut rest = text;
    loop {
        let i = rest.find(&pat)?;
        let after = &rest[i + pat.len()..];
        let after = after.trim_start();
        let after = after.strip_prefix(':')?.trim_start();
        let after = after.strip_prefix('"')?;
        let end = after.find('"')?;
        let value = &after[..end];
        if !value.is_empty() {
            return Some(value.to_string());
        }
        rest = &after[end..];
    }
}

/// 清单里所有 `"browser_download_url": "…"` 的取值（GitHub release API 的资产列表）
fn download_urls(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(v) = json_str(rest, "browser_download_url") {
        out.push(v.clone());
        match rest.find(&v) {
            Some(i) => rest = &rest[i + v.len()..],
            None => break,
        }
    }
    out
}

/// 一份清单解析出来的东西：版本必填，包与校验地址尽力而为
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: String,
    pub zip_url: Option<String>,
    pub sha_url: Option<String>,
    /// schema 1 清单里内联的摘要（`sha256:<hex>`）。有它就不用再拉 `.sha256` 文件，
    /// 三款应用（FastCompare / DbGlass / MarkDocs）共用一份清单格式。
    pub digest: Option<String>,
}

/// 解析清单文本。支持四种真实存在的形状：
/// - 统一的 `latest.json`（`{"schema":1,"releases":[{"version","assets":[{"name","url","digest"}]}]}`）
/// - GitHub release API 的 JSON（`tag_name` + `assets[].browser_download_url`）
/// - 老的自产 `latest.json`（`version` + `url` + `sha256_url`，0.2.2 及更早）
/// - 仓库根 `Cargo.toml`（只有版本，包地址回落到模板）
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    // ① 统一清单（schema 1）：三款应用同一个形状，摘要内联，不再依赖 `.sha256` 资产
    if text.contains("\"schema\"") && text.contains("\"releases\"") {
        let version = json_str(text, "version")
            .ok_or_else(|| "清单里没有 version".to_string())?
            .trim_start_matches('v')
            .to_string();
        // assets 里挑本机那一份（win64 / win64-arm64 / linux-x64 / linux-arm64）
        let urls: Vec<String> = {
            let mut out = Vec::new();
            let mut rest = text;
            while let Some(v) = json_str(rest, "url") {
                if v.starts_with("http") && !out.contains(&v) {
                    out.push(v.clone());
                }
                match rest.find(&v) {
                    Some(i) => rest = &rest[i + v.len()..],
                    None => break,
                }
            }
            out
        };
        let pick = urls
            .iter()
            .find(|u| asset_is_for_this_platform(u))
            .or_else(|| urls.iter().find(|u| is_archive(u)))
            .or_else(|| urls.first());
        let zip_url = pick.cloned();
        // 摘要是每个 asset 自带的那份，必须和挑中的 url 出自同一块：
        // 直接取全文第一个 `digest` 会拿到 assets[0]（linux-arm64）的哈希，
        // 和本平台的包对不上，升级就永远卡在「校验不通过」
        let digest = pick
            .and_then(|u| {
                let at = text.find(u.as_str())?;
                let tail = &text[at..];
                let end = tail.find("\"name\"").unwrap_or(tail.len());
                json_str(&tail[..end], "digest")
            })
            .filter(|d| d.starts_with("sha256:"));
        return Ok(Manifest {
            version,
            zip_url,
            sha_url: None,
            digest,
        });
    }
    // ② release API：tag_name 带 `v` 前缀
    if text.contains("\"tag_name\"") {
        let tag =
            json_str(text, "tag_name").ok_or_else(|| "release 里没有 tag_name".to_string())?;
        let version = tag.trim().trim_start_matches('v').to_string();
        if version.is_empty() {
            return Err("release 的 tag_name 是空的".to_string());
        }
        let urls = download_urls(text);
        let zip_url = urls
            .iter()
            .find(|u| asset_is_for_this_platform(u))
            .or_else(|| urls.iter().find(|u| is_archive(u)))
            .cloned();
        let sha_url = urls
            .iter()
            .find(|u| u.ends_with(".sha256") && asset_is_for_this_platform(u))
            .or_else(|| urls.iter().find(|u| u.ends_with(".sha256")))
            .cloned();
        return Ok(Manifest {
            version,
            zip_url,
            sha_url,
            digest: None,
        });
    }
    // ③ 老的扁平 latest.json（0.2.2 及更早发的那种）
    if text.contains("\"version\"") && !text.contains("[workspace.package]") {
        let version = json_str(text, "version").ok_or_else(|| "清单里没有 version".to_string())?;
        let zip_url = json_str(text, "url")
            .or_else(|| json_str(text, "zip"))
            .filter(|u| u.starts_with("http"));
        let sha_url = json_str(text, "sha256_url")
            .or_else(|| json_str(text, "sha_url"))
            .filter(|u| u.starts_with("http"));
        return Ok(Manifest {
            version,
            zip_url,
            sha_url,
            digest: None,
        });
    }
    // ④ Cargo.toml
    Ok(Manifest {
        version: version_from_manifest(text)?,
        zip_url: None,
        sha_url: None,
        digest: None,
    })
}

/// 本机这一份的扩展名：Windows 出 `.zip`，Linux 与 macOS 出 `.tar.gz`。
/// macOS 的包是一个 `MarkDocs.app`，只有 tar.gz 能保住可执行位和 bundle 结构。
fn platform_archive_ext() -> &'static str {
    if PLATFORM.starts_with("win") {
        ".zip"
    } else {
        ".tar.gz"
    }
}

/// 下载根：清单里的地址可能是相对的模板拼出来的，兜底就用这一个
const HOST_GITHUB: &str = "https://github.com/absln/markdocs/releases/download";

/// 按当前平台拼发布资产地址（模板里的 `win64` 只对 Windows x64 成立，四个平台得现拼）
fn release_url_for(ver: &str, host: &str) -> String {
    format!(
        "{host}/v{ver}/MarkDocs-{ver}-{PLATFORM}{}",
        platform_archive_ext()
    )
}

/// 安装包要依次尝试的地址：清单自带的那个排第一，然后是 GitHub 模板。
///
/// 二进制只在 GitHub Releases 上：CNB 只镜像仓库（清单），不放资产，所以这里没有 CNB 那条。
/// `MARKDOCS_UPDATE_PKG` 一旦显式给了就只认它（演练用）。
pub fn package_urls(ver: &str, from_manifest: Option<String>) -> Vec<String> {
    if let Ok(custom) = std::env::var("MARKDOCS_UPDATE_PKG") {
        if !custom.trim().is_empty() {
            return vec![custom.replace("{ver}", ver)];
        }
    }
    let mut out: Vec<String> = Vec::new();
    if let Some(u) = from_manifest {
        if u.starts_with("http") {
            out.push(u);
        }
    }
    out.push(release_url_for(ver, HOST_GITHUB));
    out.dedup();
    out.retain(|u| !u.is_empty());
    out
}

/// 校验文件的候选地址，顺序与 [`package_urls`] 一致
pub fn sha_urls(ver: &str, from_manifest: Option<String>) -> Vec<String> {
    if let Ok(custom) = std::env::var("MARKDOCS_UPDATE_SHA") {
        if !custom.trim().is_empty() {
            return vec![custom.replace("{ver}", ver)];
        }
    }
    let mut out: Vec<String> = Vec::new();
    if let Some(u) = from_manifest {
        if u.starts_with("http") {
            out.push(u);
        }
    }
    out.push(format!("{}.sha256", release_url_for(ver, HOST_GITHUB)));
    out.dedup();
    out.retain(|u| !u.is_empty());
    out
}

/// 依次尝试一组地址，第一个成功的就返回。
///
/// `what` 只用在报错里（「校验文件」/「安装包」），失败时把每个 host 的实际错因都拼出来，
/// 用户一眼能看出是「CNB 404」还是「GitHub 超时」。
fn fetch_first(urls: &[String], timeout_ms: i32, what: &str) -> Result<Vec<u8>, String> {
    let mut errors: Vec<String> = Vec::new();
    for url in urls {
        let host = url
            .split("//")
            .nth(1)
            .and_then(|s| s.split('/').next())
            .unwrap_or("?")
            .to_string();
        netlog(&format!("取{what} {url}"));
        match crate::net::get(url, timeout_ms) {
            Ok(bytes) => {
                netlog(&format!("  {host} 回了 {} 字节", bytes.len()));
                return Ok(bytes);
            }
            Err(e) => {
                netlog(&format!("  {host} 失败：{e}"));
                errors.push(format!("{host}：{e}"));
            }
        }
    }
    Err(format!("{what}下载失败（{}）", errors.join("；")))
}

/// 下载缓存目录：`%APPDATA%\MarkDocs\update`
pub fn update_dir() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))?;
    Some(base.join("MarkDocs").join("update"))
}

/// 从 `Cargo.toml` 文本里取 `[workspace.package]` 的 `version`。
/// 认不出就报错（多半是清单地址指错了，别拿一句「已是最新」糊过去）。
pub fn version_from_manifest(text: &str) -> Result<String, String> {
    let mut in_section = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_section = t == "[workspace.package]";
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some(rest) = t.strip_prefix("version") {
            let rest = rest.trim_start().trim_start_matches('=').trim();
            let v = rest.trim_matches('"').trim();
            if !v.is_empty() {
                return Ok(v.to_string());
            }
        }
    }
    Err("清单里没找到 [workspace.package] version".to_string())
}

/// 三段式版本号比较：`a > b` 返回 Greater。带 `-pre` 后缀的按「比正式版旧」处理。
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    fn parse(v: &str) -> ([u32; 3], bool) {
        let (core, pre) = match v.split_once('-') {
            Some((c, _)) => (c, true),
            None => (v, false),
        };
        let mut out = [0u32; 3];
        for (i, part) in core.split('.').take(3).enumerate() {
            out[i] = part.trim().parse().unwrap_or(0);
        }
        (out, pre)
    }
    let (na, pa) = parse(a);
    let (nb, pb) = parse(b);
    match na.cmp(&nb) {
        Ordering::Equal => match (pa, pb) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => Ordering::Equal,
        },
        other => other,
    }
}

// ---- SHA-256（标准实现，只为了不引依赖；有 NIST 向量兜底） ----

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_into(state: &mut [u32; 8], block: &[u8]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let mut h = *state;
    for i in 0..64 {
        let s1 = h[4].rotate_right(6) ^ h[4].rotate_right(11) ^ h[4].rotate_right(25);
        let ch = (h[4] & h[5]) ^ (!h[4] & h[6]);
        let t1 = h[7]
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = h[0].rotate_right(2) ^ h[0].rotate_right(13) ^ h[0].rotate_right(22);
        let maj = (h[0] & h[1]) ^ (h[0] & h[2]) ^ (h[1] & h[2]);
        let t2 = s0.wrapping_add(maj);
        h[7] = h[6];
        h[6] = h[5];
        h[5] = h[4];
        h[4] = h[3].wrapping_add(t1);
        h[3] = h[2];
        h[2] = h[1];
        h[1] = h[0];
        h[0] = t1.wrapping_add(t2);
    }
    for i in 0..8 {
        state[i] = state[i].wrapping_add(h[i]);
    }
}

/// 一段字节的 sha256（十六进制小写）
pub fn sha256_hex(data: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    // as_chunks 让编译器知道块长是 64 的常量，省掉运行期的余数检查
    let (blocks, rest) = data.as_chunks::<64>();
    for c in blocks {
        sha256_into(&mut state, c);
    }
    let mut tail: Vec<u8> = rest.to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    let (tail_blocks, _) = tail.as_chunks::<64>();
    for c in tail_blocks {
        sha256_into(&mut state, c);
    }
    state.iter().map(|w| format!("{w:08x}")).collect()
}

/// 从 `.sha256` 文本里取摘要（第一种写法 `<hex>  <file>`、第二种 `<hex> *<file>`）
pub fn parse_sha_line(text: &str) -> Option<String> {
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let first = t.split_whitespace().next()?;
        if first.len() == 64 && first.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(first.to_ascii_lowercase());
        }
    }
    None
}

/// 起后台线程：查清单 → 比版本 → 拉 sha → 下载 → 校验。进度写进 `Phase` 和状态栏。
pub fn begin_check() {
    if phase().is_busy() {
        return;
    }
    set_phase(Phase::Checking);
    say("正在检查更新…");
    std::thread::spawn(|| match check_and_download() {
        Ok(Some((ver, zip))) => {
            set_phase(Phase::Ready {
                ver: ver.clone(),
                zip,
            });
            say(format!("发现新版本 {ver}，可以从「文件 → 安装更新」装上"));
        }
        Ok(None) => {
            set_phase(Phase::UpToDate {
                ver: current_version().to_string(),
            });
            say(format!("已是最新版本（{}）", current_version()));
        }
        Err(e) => {
            set_phase(Phase::Failed { msg: e.clone() });
            say(format!("检查更新失败：{e}"));
        }
    });
}

/// 字节数的显示：下载进度条上的「4.0 MB / 9.8 MB」。
///
/// 用 1024 进制（和「多少兆」的日常说法一致），KB 以下不进位到小数——
/// 「820.0 B」比「820 B」难读。
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let n = bytes as f64;
    if n >= KB * KB * KB {
        format!("{:.1} GB", n / (KB * KB * KB))
    } else if n >= KB * KB {
        format!("{:.1} MB", n / (KB * KB))
    } else if n >= KB {
        format!("{:.0} KB", n / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 调试：`MARKDOCS_DEBUG_UPDATE=available|downloading|uptodate` 把更新阶段摆成指定样子，
/// 给「标题栏 ⚙ 上新版本圆点」「关于页下载进度条」这类截图验收用（不联网、不真下载）。
pub fn debug_override() -> bool {
    std::env::var_os("MARKDOCS_DEBUG_UPDATE").is_some()
}

pub fn apply_debug_env() {
    let spec = match std::env::var("MARKDOCS_DEBUG_UPDATE") {
        Ok(s) => s,
        Err(_) => return,
    };
    match spec.as_str() {
        "available" => {
            // 包不存在也没关系：这个状态只影响界面，点「安装更新」才会去读它
            let zip = update_dir()
                .map(|d| d.join("MarkDocs-debug.zip"))
                .unwrap_or_else(|| PathBuf::from("MarkDocs-debug.zip"));
            set_phase(Phase::Ready {
                ver: "0.3.2".to_string(),
                zip,
            });
            say("发现新版本 0.3.2，可以从「文件 → 安装更新」装上");
        }
        "downloading" => {
            set_phase(Phase::Downloading {
                ver: "0.3.2".to_string(),
            });
            set_progress(4_194_304, Some(10_276_864));
            say("正在下载 0.3.2…");
        }
        _ => {
            set_phase(Phase::UpToDate {
                ver: current_version().to_string(),
            });
            say(format!("已是最新版本（{}）", current_version()));
        }
    }
}

/// 调试：`MARKDOCS_NETLOG=1` 时把更新流程每一跳写进临时文件
fn netlog(msg: &str) {
    if std::env::var("MARKDOCS_NETLOG").is_err() {
        return;
    }
    let line = format!("[update] {msg}\n");
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("markdocs-net.log"))
        .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
}

/// 依次问每个清单源，取「最新的那一份」。
///
/// 关键：某个源说「不比本地新」时**不能**就此收工。CNB / Gitee 这些镜像是发版之后异步同步的，
/// 落后一个版本是常态；早先的写法在第一个能解析的源上就返回，镜像一滞后就等于「永远收不到更新」
/// （0.2.6 → 0.2.7 就这么被挡掉的）。现在规则是：
/// 谁比本地新就立刻用它；都不比本地新就继续问，最后返回问到的最新的那一份。
///
/// 全部失败时把每个源的实际错因拼成一句话返回——这样用户看到的不是「检查失败」，
/// 而是「四个源分别 404 / 超时 / 403」，能立刻判断是没发布还是网络被墙。
fn fetch_manifest() -> Result<(Manifest, String), String> {
    let mut errors: Vec<String> = Vec::new();
    let mut best: Option<(Manifest, String)> = None;
    let local = current_version();
    for url in manifest_urls() {
        let host = url
            .split("//")
            .nth(1)
            .and_then(|s| s.split('/').next())
            .unwrap_or("?")
            .to_string();
        netlog(&format!("取清单 {url}"));
        match crate::net::get(&url, MANIFEST_TIMEOUT_MS) {
            Ok(bytes) => {
                netlog(&format!("  {host} 回了 {} 字节", bytes.len()));
                match parse_manifest(&String::from_utf8_lossy(&bytes)) {
                    Ok(m) => {
                        use std::cmp::Ordering;
                        netlog(&format!("  {host} 版本 {}", m.version));
                        if compare_versions(&m.version, local) == Ordering::Greater {
                            // 已经比本地新，别再费流量问后面的源
                            return Ok((m, url));
                        }
                        // 一样新或更旧：先记下，继续问后面的源（镜像可能落后）
                        netlog("  不比本地新，继续问下一个源");
                        let take = match &best {
                            Some((b, _)) => candidate_is_newer(&m.version, Some(&b.version)),
                            None => candidate_is_newer(&m.version, None),
                        };
                        if take {
                            best = Some((m, url));
                        }
                    }
                    Err(e) => {
                        netlog(&format!("  {host} 解析失败：{e}"));
                        errors.push(format!("{host}：{e}"));
                    }
                }
            }
            Err(e) => {
                netlog(&format!("  {host} 失败：{e}"));
                errors.push(format!("{host}：{e}"));
            }
        }
    }
    if let Some(found) = best {
        return Ok(found);
    }
    Err(format!("所有更新源都失败（{}）", errors.join("；")))
}

/// 同步执行：有新版本就下好并返回 `(版本, zip 路径)`
/// 候选清单是不是目前问到的最新的那份。`cur` 为 `None` 表示还没有候选。
fn candidate_is_newer(cand: &str, cur: Option<&str>) -> bool {
    match cur {
        Some(c) => compare_versions(cand, c) == std::cmp::Ordering::Greater,
        None => true,
    }
}

fn check_and_download() -> Result<Option<(String, PathBuf)>, String> {
    netlog("开始取清单");
    let (m, _src) = fetch_manifest()?;
    let remote = m.version;
    netlog(&format!("清单版本 {remote}，本地 {}", current_version()));
    if compare_versions(&remote, current_version()) != std::cmp::Ordering::Greater {
        return Ok(None);
    }
    // 用户点过「跳过本版」：不下也不提示，安静收工；要装的话去设置里取消跳过
    if skip_version().as_deref() == Some(remote.as_str()) {
        netlog(&format!("v{remote} 被用户跳过"));
        return Ok(None);
    }
    // 摘要优先用清单内联的那份（schema 1）；老清单没有才去拉 `.sha256`
    let want = match m.digest.clone() {
        Some(d) => {
            let hex = d.trim_start_matches("sha256:").trim().to_ascii_lowercase();
            netlog("摘要来自清单（schema 1）");
            hex
        }
        None => {
            let sha_text = fetch_first(
                &sha_urls(&remote, m.sha_url.clone()),
                MANIFEST_TIMEOUT_MS,
                "校验文件",
            )
            .map_err(|e| format!("{e}（先确认 v{remote} 的 release 里挂了 .sha256）"))?;
            netlog(&format!("校验文件到手 {} 字节", sha_text.len()));
            parse_sha_line(&String::from_utf8_lossy(&sha_text))
                .ok_or_else(|| "校验文件里没有 sha256".to_string())?
        }
    };

    set_phase(Phase::Downloading {
        ver: remote.clone(),
    });
    set_progress(0, None);
    say(format!("正在下载 {remote}…"));
    // 逐个源试，不「取到第一个能下的就用」：镜像侧可能出现过「清单是旧的、包被重发过」的
    // 情况（同一条流水线重打 tag 就会这样），这时第一个源的摘要对不上，换下一个源往往就好了。
    // 只有所有源都对不上才报错，并且把各源的实际摘要都摊出来，方便判断是镜像滞后还是真被篡改。
    let mut bytes: Option<Vec<u8>> = None;
    let mut mismatches: Vec<String> = Vec::new();
    let mut dl_errors: Vec<String> = Vec::new();
    for url in package_urls(&remote, m.zip_url.clone()) {
        let host = url
            .split("//")
            .nth(1)
            .and_then(|s| s.split('/').next())
            .unwrap_or("?")
            .to_string();
        netlog(&format!("取安装包 {url}"));
        // 换源重下时进度归零：条子不能接着上一个源的数字往上跳
        set_progress(0, None);
        // 走流式读：每收一块把「已收 / 总长」写进全局，界面每 200ms 取一次画进度条
        match crate::net::get_stream(&url, PACKAGE_TIMEOUT_MS, &mut |done, total| {
            set_progress(done, total);
        }) {
            Ok(b) => {
                netlog(&format!("  {host} 回了 {} 字节", b.len()));
                let got = sha256_hex(&b);
                if got == want {
                    bytes = Some(b);
                    break;
                }
                netlog(&format!("  {host} 摘要对不上（实际 {got}），换下一个源"));
                mismatches.push(format!("{host}：实际 {got}"));
            }
            Err(e) => {
                netlog(&format!("  {host} 失败：{e}"));
                dl_errors.push(format!("{host}：{e}"));
            }
        }
    }
    let bytes = match bytes {
        Some(b) => b,
        None if !mismatches.is_empty() => {
            return Err(format!(
                "校验不通过（期望 {want}；{}），已丢弃",
                mismatches.join("；")
            ));
        }
        None => return Err(format!("安装包下载失败（{}）", dl_errors.join("；"))),
    };
    let dir = update_dir().ok_or_else(|| "找不到缓存目录".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("建缓存目录失败：{e}"))?;
    let zip = dir.join(format!(
        "MarkDocs-{remote}-{PLATFORM}{}",
        platform_archive_ext()
    ));
    std::fs::write(&zip, &bytes).map_err(|e| format!("写包失败：{e}"))?;
    Ok(Some((remote, zip)))
}

/// 等本进程退出的 helper 脚本内容（Windows：PowerShell 解 zip 覆盖 exe）
#[cfg(windows)]
pub fn helper_script() -> &'static str {
    r#"# MarkDocs 自更新 helper：等旧进程退出 → 解压 → 覆盖 exe → 重启
param(
  [Parameter(Mandatory=$true)][int]$OldPid,
  [Parameter(Mandatory=$true)][string]$Zip,
  [Parameter(Mandatory=$true)][string]$Exe,
  [Parameter(Mandatory=$true)][string]$Temp
)
$ErrorActionPreference = 'Stop'
# 最多等 60 秒，进程卡住也不能永远挂着
$deadline = (Get-Date).AddSeconds(60)
while ((Get-Date) -lt $deadline) {
    $p = Get-Process -Id $OldPid -ErrorAction SilentlyContinue
    if (-not $p) { break }
    Start-Sleep -Milliseconds 200
}
Start-Sleep -Milliseconds 300
if (Test-Path $Temp) { Remove-Item $Temp -Recurse -Force -ErrorAction SilentlyContinue }
Expand-Archive -Path $Zip -DestinationPath $Temp -Force
$new = Join-Path $Temp 'MarkDocs.exe'
if (-not (Test-Path $new)) { throw "包里没有 MarkDocs.exe" }
Copy-Item $new $Exe -Force
Remove-Item (Split-Path $Zip) -Recurse -Force -ErrorAction SilentlyContinue
Start-Process $Exe
"#
}

/// 等本进程退出的 helper 脚本内容（macOS / Linux：sh 解 tar.gz 覆盖二进制或 .app）。
///
/// 和 Windows 版的取舍一致：只做「等退出 → 解包 → 覆盖 → 重启」，不做增量；
/// 失败时新包留在临时目录里，旧版本原地不动，用户至少还能继续用。
#[cfg(not(windows))]
pub fn unix_helper_script() -> &'static str {
    r#"#!/bin/sh
# $1 旧进程 pid，$2 包（tar.gz），$3 覆盖目标（可执行文件或 .app），$4 临时目录
OLD_PID=$1
ARCHIVE=$2
TARGET=$3
TEMP=$4
# 最多等 60 秒：进程卡住也不能永远挂着
i=0
while kill -0 "$OLD_PID" 2>/dev/null && [ "$i" -lt 300 ]; do
  sleep 0.2
  i=$((i + 1))
done
sleep 0.3
EXTRACT="$TEMP/extract"
rm -rf "$EXTRACT"
mkdir -p "$EXTRACT"
tar -xzf "$ARCHIVE" -C "$EXTRACT" || exit 1
if [ -d "$EXTRACT/MarkDocs.app" ]; then
  NEW="$EXTRACT/MarkDocs.app"
  OPEN="$TARGET/Contents/MacOS/MarkDocs"
  rm -rf "$TARGET.old"
  mv "$TARGET" "$TARGET.old" || exit 1
  cp -R "$NEW" "$TARGET" || { mv "$TARGET.old" "$TARGET"; exit 1; }
  rm -rf "$TARGET.old"
else
  NEW=$(find "$EXTRACT" -type f -name MarkDocs -perm -u+x | head -1)
  [ -n "$NEW" ] || exit 1
  cp "$NEW" "$TARGET" || exit 1
  chmod +x "$TARGET"
  OPEN="$TARGET"
fi
rm -rf "$TEMP"
"$OPEN" >/dev/null 2>&1 &
"#
}

/// 从可执行文件路径回到它所属的 `.app` 根：`X/MarkDocs.app/Contents/MacOS/MarkDocs` → `X/MarkDocs.app`。
/// 不是 bundle（比方直接跑 target/release 里的二进制）就原样返回文件路径。
#[cfg(not(windows))]
fn install_target(exe: &std::path::Path) -> std::path::PathBuf {
    let text = exe.to_string_lossy().to_string();
    match text.rfind(".app/Contents/MacOS/") {
        Some(i) => std::path::PathBuf::from(&text[..i + 4]),
        None => exe.to_path_buf(),
    }
}

/// 把 helper 落盘并起进程；成功后调用方应立刻退出应用
#[cfg(windows)]
pub fn install(zip: &std::path::Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("取不到自己的路径：{e}"))?;
    let temp = std::env::temp_dir().join(format!("markdocs-update-{}", std::process::id()));
    let helper = temp.with_extension("ps1");
    std::fs::write(&helper, helper_script()).map_err(|e| format!("写 helper 失败：{e}"))?;
    let pid = std::process::id();
    std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&helper)
        .arg("-OldPid")
        .arg(pid.to_string())
        .arg("-Zip")
        .arg(zip)
        .arg("-Exe")
        .arg(&exe)
        .arg("-Temp")
        .arg(&temp)
        .spawn()
        .map_err(|e| format!("起 helper 失败：{e}"))?;
    Ok(())
}

/// 把 helper 落盘并起进程；成功后调用方应立刻退出应用
#[cfg(not(windows))]
pub fn install(archive: &std::path::Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("取不到自己的路径：{e}"))?;
    let target = install_target(&exe);
    let temp = std::env::temp_dir().join(format!("markdocs-update-{}", std::process::id()));
    std::fs::create_dir_all(&temp).map_err(|e| format!("建临时目录失败：{e}"))?;
    let helper = temp.join("install.sh");
    std::fs::write(&helper, unix_helper_script()).map_err(|e| format!("写 helper 失败：{e}"))?;
    std::process::Command::new("/bin/sh")
        .arg(&helper)
        .arg(std::process::id().to_string())
        .arg(archive)
        .arg(&target)
        .arg(&temp)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("起 helper 失败：{e}"))?;
    Ok(())
}

/// 自动检查的开关：`MARKDOCS_UPDATE_CHECK=1` 或 `ui.txt` 里 `update=1`
/// 「启动时自动检查」的运行时值：启动时由 `ui.txt` 的 `update=` 装进来，
/// 设置窗里改它就只动这个静态（落盘统一走 `persist::ui_save`）。
/// 三态：`None` = 还没人设过（这时才去读文件），`Some(..)` = 启动流程或设置窗定下的值。
///
/// 用 `Option` 而不是 `bool` 的区别很关键：写盘时要写「用户现在选的是什么」，
/// 不能写「按文件算出来的是什么」——后者拿旧文件当输入，关一次永远关不掉。
static AUTO_CHECK: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);

pub fn set_auto_check(on: bool) {
    if let Ok(mut slot) = AUTO_CHECK.lock() {
        *slot = Some(on);
    }
}

/// 当前明确设定过的值；`None` 表示还没人设过。落盘用它，别用会去读文件的 `auto_check_enabled`。
pub fn auto_check_setting() -> Option<bool> {
    AUTO_CHECK.lock().ok().and_then(|slot| *slot)
}

pub fn auto_check_enabled() -> bool {
    if std::env::var("MARKDOCS_UPDATE_CHECK")
        .map(|v| v == "1")
        .unwrap_or(false)
    {
        return true;
    }
    // 启动流程 / 设置窗已经设过，以它为准
    if let Some(on) = auto_check_setting() {
        return on;
    }
    // 兜底读文件：老版本只有这一处能表达「开着」
    let Some(ui) = crate::persist::ui_file() else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(ui) else {
        return false;
    };
    text.lines().any(|l| {
        l.split_once('=')
            .map(|(k, v)| k.trim() == "update" && v.trim() == "1")
            .unwrap_or(false)
    })
}

/// 等一会儿再查：启动即查会和首屏抢带宽，缓几秒没人察觉
pub fn begin_check_delayed() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(5));
        begin_check();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 选源规则：镜像落后一个版本时，后面那个更新的清单必须顶上来。
    #[test]
    fn newest_manifest_wins_over_stale_mirror() {
        // 没有任何候选：第一份能解析的清单先收下（哪怕它和本地一样新）
        assert!(candidate_is_newer("0.2.7", None));
        // 镜像说 0.2.7，GitHub 说 0.2.8 → 后者更好
        assert!(candidate_is_newer("0.2.8", Some("0.2.7")));
        // 反过来不行：别被落后的镜像把版本拽回去
        assert!(!candidate_is_newer("0.2.7", Some("0.2.8")));
        // 一样新不算更好，保持先到的那份（省得来回换源）
        assert!(!candidate_is_newer("0.2.8", Some("0.2.8")));
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 跨 block（>56 字节，触发补位分支）
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn reads_version_from_manifest_section() {
        let text = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"1.2.3\"\nedition = \"2024\"\n";
        assert_eq!(version_from_manifest(text).unwrap(), "1.2.3");
        // 别把 [package] 里的版本当清单版本
        let other = "[package]\nname = \"x\"\nversion = \"9.9.9\"\n\n[workspace.package]\nversion = \"0.4.0\"\n";
        assert_eq!(version_from_manifest(other).unwrap(), "0.4.0");
        assert!(version_from_manifest("version = \"1.0.0\"\n").is_err());
    }

    #[test]
    fn compares_versions() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("0.2.0", "0.1.2"), Greater);
        assert_eq!(compare_versions("0.1.10", "0.1.9"), Greater);
        assert_eq!(compare_versions("1.0.0", "1.0.0"), Equal);
        assert_eq!(compare_versions("0.2.0-beta", "0.2.0"), Less);
        assert_eq!(compare_versions("0.1", "0.1.0"), Equal);
    }

    #[test]
    fn formats_download_bytes() {
        // 进度条上的「4.0 MB / 9.8 MB」：1024 进制，KB 以下不带小数
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(820), "820 B");
        assert_eq!(format_bytes(1024), "1 KB");
        assert_eq!(format_bytes(4_194_304), "4.0 MB");
        assert_eq!(format_bytes(10_276_864), "9.8 MB");
        assert_eq!(format_bytes(3_221_225_472), "3.0 GB");
    }

    #[test]
    fn parses_release_api_manifest() {
        let text = r#"{
  "tag_name": "v0.2.2",
  "assets": [
    {"name": "MarkDocs-0.2.2-win64.zip", "browser_download_url": "https://github.com/absln/markdocs/releases/download/v0.2.2/MarkDocs-0.2.2-win64.zip"},
    {"name": "MarkDocs-0.2.2-win64.zip.sha256", "browser_download_url": "https://github.com/absln/markdocs/releases/download/v0.2.2/MarkDocs-0.2.2-win64.zip.sha256"}
  ]
}"#;
        let m = parse_manifest(text).unwrap();
        assert_eq!(m.version, "0.2.2");
        assert!(m.zip_url.unwrap().ends_with("MarkDocs-0.2.2-win64.zip"));
        assert!(m.sha_url.unwrap().ends_with(".sha256"));
    }

    #[test]
    fn parses_schema1_manifest() {
        // 三款应用统一后的清单：摘要内联，不再挂 .sha256 资产
        let text = r#"{
  "schema": 1,
  "releases": [
    {
      "version": "0.3.0",
      "date": "2026-12-20",
      "assets": [
        {
          "name": "MarkDocs-0.3.0-win64.zip",
          "url": "https://github.com/absln/markdocs/releases/download/v0.3.0/MarkDocs-0.3.0-win64.zip",
          "digest": "sha256:3f1c0d"
        }
      ]
    }
  ]
}"#;
        let m = parse_manifest(text).unwrap();
        assert_eq!(m.version, "0.3.0");
        assert!(m.zip_url.unwrap().ends_with("MarkDocs-0.3.0-win64.zip"));
        assert_eq!(m.sha_url, None);
        assert_eq!(m.digest.as_deref(), Some("sha256:3f1c0d"));
    }

    #[test]
    fn schema1_digest_belongs_to_the_picked_asset() {
        // 真清单里 assets 按平台排，第一个是 linux-arm64：摘要必须跟着挑中的那份走
        let text = format!(
            r#"{{"schema":1,"releases":[{{"version":"0.3.16","assets":[
  {{"name":"MarkDocs-0.3.16-linux-arm64.tar.gz","url":"https://e.test/MarkDocs-0.3.16-linux-arm64.tar.gz","digest":"sha256:aaaa"}},
  {{"name":"MarkDocs-0.3.16-{PLATFORM}.zip","url":"https://e.test/MarkDocs-0.3.16-{PLATFORM}.zip","digest":"sha256:bbbb"}}]}}]}}"#
        );
        let m = parse_manifest(&text).unwrap();
        let url = m.zip_url.as_deref().unwrap();
        assert!(url.contains(PLATFORM) && url.ends_with(".zip"), "{url}");
        assert_eq!(m.digest.as_deref(), Some("sha256:bbbb"));
    }

    #[test]
    fn parses_self_published_latest_json() {
        let text = r#"{"version":"1.4.0","url":"https://example.com/a.zip","sha256":"00"}"#;
        let m = parse_manifest(text).unwrap();
        assert_eq!(m.version, "1.4.0");
        assert_eq!(m.zip_url.as_deref(), Some("https://example.com/a.zip"));
        // 没给校验地址就回落到模板（由调用方补）
        assert_eq!(m.sha_url, None);
    }

    #[test]
    fn parses_cargo_manifest_without_asset_urls() {
        let text = "[workspace.package]\nversion = \"0.3.0\"\n";
        let m = parse_manifest(text).unwrap();
        assert_eq!(m.version, "0.3.0");
        assert!(m.zip_url.is_none() && m.sha_url.is_none());
    }

    #[test]
    fn auto_sources_start_with_cnb_and_have_no_gitee() {
        // 默认链路：CNB（腾讯云 CDN）打头，后面 GitHub 三条 + Cargo.toml 兜底；
        // Gitee 侧不建仓库了，一条都不该出现
        if std::env::var("MARKDOCS_UPDATE_URL").is_err() {
            set_source_pref("auto");
            let urls = manifest_urls();
            assert!(urls[0].starts_with("https://cnb.cool/"), "{:?}", urls);
            assert!(
                urls.iter()
                    .any(|u| u.starts_with("https://api.github.com/")),
                "{:?}",
                urls
            );
            assert!(urls.iter().all(|u| !u.contains("gitee.com")), "{:?}", urls);
            assert_eq!(urls.len(), 5);
            // 选了 GitHub 就把它提前，CNB 沉到最后兜底
            set_source_pref("github");
            let gh = manifest_urls();
            assert!(gh[0].starts_with("https://api.github.com/"), "{:?}", gh);
            assert!(gh.last().unwrap().starts_with("https://cnb.cool/"));
            set_source_pref("auto");
        }
    }

    #[test]
    fn package_candidates_carry_the_manifest_and_the_github_template() {
        // 清单给的是 GitHub 地址：它排第一，模板补一份同版本同名的
        let urls = package_urls(
            "9.9.9",
            Some("https://github.com/x/y/releases/download/v9.9.9/a.zip".into()),
        );
        assert_eq!(urls.len(), 2, "{:?}", urls);
        assert!(urls[0].contains("github.com/"));
        assert!(urls.iter().all(|u| !u.contains("gitee.com")), "{:?}", urls);
        assert!(urls.iter().all(|u| !u.contains("cnb.cool/")), "{:?}", urls);
        assert!(urls.iter().all(|u| u.contains("9.9.9")), "{:?}", urls);
        // 清单没给地址：只剩模板
        let plain = package_urls("9.9.9", None);
        assert!(plain[0].starts_with("https://github.com/"), "{:?}", plain);
        let sha = sha_urls("9.9.9", None);
        assert!(sha[0].ends_with(".sha256"), "{:?}", sha);
        assert!(sha.iter().all(|u| u.contains(PLATFORM)), "{:?}", sha);
    }

    #[test]
    fn platform_pick_does_not_confuse_arm64_with_x64() {
        // `win64` 是 `win64-arm64` 的前缀：必须靠「紧跟扩展名」把两者分开
        assert_eq!(
            asset_is_for_this_platform("MarkDocs-0.2.2-win64-arm64.zip"),
            PLATFORM == "win64-arm64"
        );
        assert!(asset_is_for_this_platform(&format!(
            "MarkDocs-0.2.2-{PLATFORM}.zip"
        )));
        assert!(!asset_is_for_this_platform("MarkDocs-0.2.2-macos-x64.zip"));
        // 校验文件（`.zip.sha256`）也算本平台
        assert!(asset_is_for_this_platform(&format!(
            "MarkDocs-0.2.2-{PLATFORM}.zip.sha256"
        )));
        // 四平台串必须和 release.yml 的 matrix 一一对应
        assert!(
            matches!(
                PLATFORM,
                "win64" | "win64-arm64" | "linux-x64" | "linux-arm64"
            ),
            "PLATFORM={PLATFORM}"
        );
    }

    #[test]
    fn parses_sha_lines() {
        let a = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  MarkDocs.zip\n";
        assert_eq!(
            parse_sha_line(a).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert!(parse_sha_line("# 注释\n没东西\n").is_none());
    }

    #[test]
    fn skip_version_drops_the_v_prefix() {
        set_skip_version(Some("v0.5.1"));
        assert_eq!(skip_version().as_deref(), Some("0.5.1"));
        set_skip_version(None);
        assert_eq!(skip_version(), None);
    }
}
