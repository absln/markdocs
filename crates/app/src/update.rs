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

/// 版本清单：本仓 `Cargo.toml` 的 raw 地址（和 package.ps1 / release.yml 用的是同一个版本真源）
pub const DEFAULT_MANIFEST: &str = "https://raw.githubusercontent.com/absln/markdocs/master/Cargo.toml";
/// 发布包模板（由 .github/workflows/release.yml 产出，文件名不能改）
pub const RELEASE_URL: &str = "https://github.com/absln/markdocs/releases/download/v{ver}/MarkDocs-{ver}-win64.zip";
/// 校验文件（同目录，内容 `sha256  文件名`，由 package.ps1 生成）
pub const SHA_URL: &str =
    "https://github.com/absln/markdocs/releases/download/v{ver}/MarkDocs-{ver}-win64.zip.sha256";

/// 清单请求超时（计划里写死 5s）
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
    Downloading { ver: String },
    Ready { ver: String, zip: PathBuf },
    Failed { msg: String },
}

static PHASE: Mutex<Phase> = Mutex::new(Phase::Idle);
/// 给状态栏的一次性消息（后台线程写，界面轮询取）
static MSG: Mutex<Option<String>> = Mutex::new(None);

pub fn phase() -> Phase {
    PHASE.lock().map(|p| p.clone()).unwrap_or(Phase::Idle)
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

/// 版本清单地址：`MARKDOCS_UPDATE_URL` 可覆盖（测试 / 内网镜像用）
pub fn manifest_url() -> String {
    std::env::var("MARKDOCS_UPDATE_URL").unwrap_or_else(|_| DEFAULT_MANIFEST.to_string())
}

/// 安装包地址模板（`{ver}` 占位）；`MARKDOCS_UPDATE_PKG` 可覆盖
pub fn package_url(ver: &str) -> String {
    let tpl = std::env::var("MARKDOCS_UPDATE_PKG").unwrap_or_else(|_| RELEASE_URL.to_string());
    tpl.replace("{ver}", ver)
}

/// 校验文件地址模板；`MARKDOCS_UPDATE_SHA` 可覆盖
pub fn sha_url(ver: &str) -> String {
    let tpl = std::env::var("MARKDOCS_UPDATE_SHA").unwrap_or_else(|_| SHA_URL.to_string());
    tpl.replace("{ver}", ver)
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
        w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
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
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut chunks = data.chunks_exact(64);
    for c in &mut chunks {
        sha256_into(&mut state, c);
    }
    let rest = chunks.remainder();
    let mut tail: Vec<u8> = rest.to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for c in tail.chunks_exact(64) {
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
    if matches!(phase(), Phase::Checking | Phase::Downloading { .. }) {
        return;
    }
    set_phase(Phase::Checking);
    say("正在检查更新…");
    std::thread::spawn(|| {
        match check_and_download() {
            Ok(Some((ver, zip))) => {
                set_phase(Phase::Ready { ver: ver.clone(), zip });
                say(format!("发现新版本 {ver}，可以从「文件 → 安装更新」装上"));
            }
            Ok(None) => {
                set_phase(Phase::Idle);
                say(format!("已是最新版本（{}）", current_version()));
            }
            Err(e) => {
                set_phase(Phase::Failed { msg: e.clone() });
                say(format!("检查更新失败：{e}"));
            }
        }
    });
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

/// 同步执行：有新版本就下好并返回 `(版本, zip 路径)`
fn check_and_download() -> Result<Option<(String, PathBuf)>, String> {
    netlog("开始取清单");
    let manifest = crate::net::get(&manifest_url(), MANIFEST_TIMEOUT_MS)
        .map_err(|e| format!("取清单失败：{e}"))?;
    netlog(&format!("清单到手 {} 字节", manifest.len()));
    let text = String::from_utf8_lossy(&manifest);
    let remote = version_from_manifest(&text)?;
    netlog(&format!("清单版本 {remote}，本地 {}", current_version()));
    if compare_versions(&remote, current_version()) != std::cmp::Ordering::Greater {
        return Ok(None);
    }
    let sha_url = sha_url(&remote);
    let sha_text = crate::net::get(&sha_url, MANIFEST_TIMEOUT_MS)
        .map_err(|e| format!("取校验文件失败：{e}"))?;
    netlog(&format!("校验文件到手 {} 字节", sha_text.len()));
    let want = parse_sha_line(&String::from_utf8_lossy(&sha_text))
        .ok_or_else(|| "校验文件里没有 sha256".to_string())?;

    set_phase(Phase::Downloading { ver: remote.clone() });
    say(format!("正在下载 {remote}…"));
    let zip_url = package_url(&remote);
    let bytes = crate::net::get(&zip_url, PACKAGE_TIMEOUT_MS)
        .map_err(|e| format!("下载失败：{e}"))?;
    netlog(&format!("包到手 {} 字节", bytes.len()));
    let got = sha256_hex(&bytes);
    if got != want {
        return Err(format!("校验不通过（期望 {want}，实际 {got}），已丢弃"));
    }
    let dir = update_dir().ok_or_else(|| "找不到缓存目录".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("建缓存目录失败：{e}"))?;
    let zip = dir.join(format!("MarkDocs-{remote}-win64.zip"));
    std::fs::write(&zip, &bytes).map_err(|e| format!("写包失败：{e}"))?;
    Ok(Some((remote, zip)))
}

/// 等本进程退出的 helper 脚本内容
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

/// 把 helper 落盘并起进程；成功后调用方应立刻退出应用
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

/// 自动检查的开关：`MARKDOCS_UPDATE_CHECK=1` 或 `ui.txt` 里 `update=1`
pub fn auto_check_enabled() -> bool {
    if std::env::var("MARKDOCS_UPDATE_CHECK").map(|v| v == "1").unwrap_or(false) {
        return true;
    }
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
    fn parses_sha_lines() {
        let a = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  MarkDocs.zip\n";
        assert_eq!(parse_sha_line(a).unwrap(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert!(parse_sha_line("# 注释\n没东西\n").is_none());
    }
}