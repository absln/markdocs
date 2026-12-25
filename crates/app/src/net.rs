//! 极简 HTTP 客户端：只管「拿一段字节」「发一段 JSON」。
//!
//! 为什么不用 reqwest / ureq：这个项目只有两处联网需求（拉远程图片、调本机
//! PicGo 的 HTTP 服务），为此背上一条 TLS 依赖链、让 release 包大一两兆不划算。
//! Windows 自带 WinHTTP 就在系统 DLL 里，直接 ffy 调它：零新增依赖、零体积增长，
//! 证书链、代理、企业网络策略全都跟系统走（这正是桌面软件该有的行为）。
//!
//! 约束：
//! - 全部是**阻塞**调用，调用方必须放在后台线程或明确的「一次只做一张」额度里；
//! - 只支持 http / https，其它 scheme 直接拒；
//! - 非 2xx 一律当失败，把状态码写进错误里。

/// Windows 的 WinHTTP 要宽字符串与裸指针；这两个只在那个后端用得到，
/// 非 Windows 编译时留着就是 dead_code（CI 的 `-D warnings` 会红），所以按平台收起来。
#[cfg(windows)]
use std::ffi::c_void;

/// 一次抓取的上限：超过就当失败（防止有人贴了个 200MB 的图把内存吃光）
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// 网络错误，带人话
pub type NetResult<T> = Result<T, String>;

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 把 URL 拆成 (是否 https, host, port, path)
///
/// 两个后端都用它：WinHTTP 要拆开喂 FFI，ureq 那边拿它做同一套入参校验，
/// 所以测试里的几条断言在两平台上都算数。
fn split_url(url: &str) -> NetResult<(bool, String, u16, String)> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("只支持 http/https：{url}"));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err(format!("URL 里没有主机名：{url}"));
    }
    let (host, port) = match authority.rsplit_once(':') {
        // 只有「带冒号且冒号后面全是数字」才当端口，IPv6 字面量不走这条
        Some((h, p)) if !h.is_empty() && p.parse::<u16>().is_ok() => {
            (h.to_string(), p.parse::<u16>().unwrap())
        }
        _ => (authority.to_string(), if secure { 443 } else { 80 }),
    };
    Ok((secure, host, port, path.to_string()))
}

#[cfg(windows)]
mod imp {
    use super::*;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> isize;
        fn WinHttpConnect(session: isize, host: *const u16, port: u16, reserved: u32) -> isize;
        fn WinHttpOpenRequest(
            connect: isize,
            verb: *const u16,
            path: *const u16,
            version: *const u16,
            referrer: *const u16,
            types: *const *const u16,
            flags: u32,
        ) -> isize;
        fn WinHttpSendRequest(
            request: isize,
            headers: *const u16,
            headers_len: u32,
            optional: *const c_void,
            optional_len: u32,
            total: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: isize, reserved: *mut c_void) -> i32;
        fn WinHttpReadData(
            request: isize,
            buffer: *mut c_void,
            to_read: u32,
            read: *mut u32,
        ) -> i32;
        fn WinHttpQueryHeaders(
            request: isize,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            buffer_len: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpSetTimeouts(
            handle: isize,
            resolve: i32,
            connect: i32,
            send: i32,
            receive: i32,
        ) -> i32;
        fn WinHttpSetOption(handle: isize, option: u32, buffer: *mut c_void, len: u32) -> i32;
        fn WinHttpCloseHandle(handle: isize) -> i32;
    }

    const ACCESS_DEFAULT_PROXY: u32 = 0;
    const FLAG_SECURE: u32 = 0x0080_0000;
    const OPTION_REDIRECT_POLICY: u32 = 88;
    const REDIRECT_MAX: u32 = 5;
    const QUERY_STATUS_CODE: u32 = 19;
    /// 内容长度：下载进度条的分母（64 位值，不是 DWORD）
    const QUERY_CONTENT_LENGTH: u32 = 5;
    const QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

    /// 句柄的 Drop 包装：任何一步失败，前面已经建好的句柄都要关掉
    struct Handle(isize);
    impl Drop for Handle {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    /// `GET` / `POST` 共用的一条路。
    ///
    /// `on_progress` 每收完一块就回调一次 `(已收字节, 总字节)`——总字节取自
    /// `Content-Length`，chunked 响应没有这个头时给 `None`（界面上就只报「已下载」）。
    /// 一次性请求（图片、清单、PicGo）传 `None`，不多付任何代价。
    fn request(
        url: &str,
        verb: &str,
        body: Option<&[u8]>,
        content_type: Option<&str>,
        timeout_ms: i32,
        mut on_progress: Option<&mut dyn FnMut(u64, Option<u64>)>,
    ) -> NetResult<(u16, Vec<u8>)> {
        let (secure, host, port, path) = split_url(url)?;
        let agent = wide("MarkDocs");
        let host_w = wide(&host);
        let path_w = wide(&path);
        let verb_w = wide(verb);
        unsafe {
            let session = Handle(WinHttpOpen(
                agent.as_ptr(),
                ACCESS_DEFAULT_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            ));
            if session.0 == 0 {
                return Err("WinHTTP 初始化失败".to_string());
            }
            let _ = WinHttpSetTimeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
            let mut policy = REDIRECT_MAX;
            let _ = WinHttpSetOption(
                session.0,
                OPTION_REDIRECT_POLICY,
                &mut policy as *mut u32 as *mut c_void,
                4,
            );
            let connect = Handle(WinHttpConnect(session.0, host_w.as_ptr(), port, 0));
            if connect.0 == 0 {
                return Err(format!("连不上 {host}"));
            }
            let flags = if secure { FLAG_SECURE } else { 0 };
            let req = Handle(WinHttpOpenRequest(
                connect.0,
                verb_w.as_ptr(),
                path_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                flags,
            ));
            if req.0 == 0 {
                return Err(format!("打不开请求：{path}"));
            }
            let headers = content_type.map(|ct| wide(&format!("Content-Type: {ct}\r\n")));
            let (hdr_ptr, hdr_len) = match &headers {
                Some(h) => (h.as_ptr(), (h.len() - 1) as u32),
                None => (std::ptr::null(), 0),
            };
            let (body_ptr, body_len) = match body {
                Some(b) => (b.as_ptr() as *const c_void, b.len() as u32),
                None => (std::ptr::null(), 0),
            };
            if WinHttpSendRequest(req.0, hdr_ptr, hdr_len, body_ptr, body_len, body_len, 0) == 0 {
                return Err(format!("发请求失败：{host}{path}"));
            }
            if WinHttpReceiveResponse(req.0, std::ptr::null_mut()) == 0 {
                return Err(format!("没有响应：{host}{path}"));
            }
            // 状态码：非 2xx 直接当失败
            let mut status: u32 = 0;
            let mut len = std::mem::size_of::<u32>() as u32;
            let ok = WinHttpQueryHeaders(
                req.0,
                QUERY_STATUS_CODE | QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut status as *mut u32 as *mut c_void,
                &mut len,
                std::ptr::null_mut(),
            );
            if ok == 0 {
                return Err("读不到 HTTP 状态码".to_string());
            }
            // 内容长度（没有就留 None）：下载进度条靠它算百分比
            let mut total: u64 = 0;
            let mut total_len = std::mem::size_of::<u64>() as u32;
            let total = if WinHttpQueryHeaders(
                req.0,
                QUERY_CONTENT_LENGTH | QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut total as *mut u64 as *mut c_void,
                &mut total_len,
                std::ptr::null_mut(),
            ) != 0
                && total > 0
            {
                Some(total)
            } else {
                None
            };
            let mut out: Vec<u8> = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut read: u32 = 0;
                if WinHttpReadData(
                    req.0,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut read,
                ) == 0
                {
                    return Err(format!("读响应中断（已收 {} 字节）", out.len()));
                }
                if read == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..read as usize]);
                if out.len() > MAX_BYTES {
                    return Err(format!("响应超过 {} MB，拒收", MAX_BYTES / 1024 / 1024));
                }
                if let Some(cb) = on_progress.as_deref_mut() {
                    cb(out.len() as u64, total);
                }
            }
            Ok((status as u16, out))
        }
    }

    pub fn get(url: &str, timeout_ms: i32) -> NetResult<Vec<u8>> {
        let (status, body) = request(url, "GET", None, None, timeout_ms, None)?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        Ok(body)
    }

    /// 带进度的 `GET`：和 [`get`] 同一条路，只是每收一块回调一次 `(已收, 总长)`。
    pub fn get_stream(
        url: &str,
        timeout_ms: i32,
        on_progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> NetResult<Vec<u8>> {
        let (status, body) = request(url, "GET", None, None, timeout_ms, Some(on_progress))?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        Ok(body)
    }

    pub fn post_json(url: &str, json: &str, timeout_ms: i32) -> NetResult<Vec<u8>> {
        let (status, body) = request(
            url,
            "POST",
            Some(json.as_bytes()),
            Some("application/json"),
            timeout_ms,
            None,
        )?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        Ok(body)
    }

    /// 探活：只要对面回话就算活着（404 也算 —— 说明服务在，只是没这个路径）
    pub fn alive(url: &str, timeout_ms: i32) -> bool {
        request(url, "GET", None, None, timeout_ms, None).is_ok()
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    /// 非 Windows 没有系统自带的 HTTP 客户端，用 ureq（阻塞 + rustls）。
    /// 只在别的平台编进来，Windows 侧仍然零新增依赖、零体积增长。
    fn agent(timeout_ms: i32) -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_millis(
                timeout_ms.max(1) as u64
            )))
            .build()
            .into()
    }

    /// 统一收口：状态码非 2xx 当失败，正文按 `MAX_BYTES` 截停
    fn finish(mut response: ureq::http::Response<ureq::Body>) -> NetResult<Vec<u8>> {
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_BYTES as u64)
            .read_to_vec()
            .map_err(|e| format!("读取响应失败：{e}"))?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        Ok(body)
    }

    pub fn get(url: &str, timeout_ms: i32) -> NetResult<Vec<u8>> {
        // 和 Windows 侧同一套校验：只认 http/https，必须有主机名
        split_url(url)?;
        let response = agent(timeout_ms)
            .get(url)
            .call()
            .map_err(|e| format!("请求失败：{e}"))?;
        finish(response)
    }

    /// 带进度的 `GET`：和 Windows 侧同一套语义——每读一块回调 `(已收, 总长)`，
    /// 总长取自 `Content-Length`（chunked 响应给 `None`）。
    pub fn get_stream(
        url: &str,
        timeout_ms: i32,
        on_progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> NetResult<Vec<u8>> {
        use std::io::Read;

        split_url(url)?;
        let mut response = agent(timeout_ms)
            .get(url)
            .call()
            .map_err(|e| format!("请求失败：{e}"))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        let total = response
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        let mut out: Vec<u8> = Vec::new();
        let mut reader = response
            .body_mut()
            .with_config()
            .limit(MAX_BYTES as u64)
            .reader();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("读取响应失败：{e}"))?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
            on_progress(out.len() as u64, total);
        }
        Ok(out)
    }

    pub fn post_json(url: &str, json: &str, timeout_ms: i32) -> NetResult<Vec<u8>> {
        split_url(url)?;
        let response = agent(timeout_ms)
            .post(url)
            .header("Content-Type", "application/json")
            .send(json)
            .map_err(|e| format!("请求失败：{e}"))?;
        finish(response)
    }

    pub fn alive(url: &str, timeout_ms: i32) -> bool {
        get(url, timeout_ms).is_ok()
    }
}

pub use imp::{alive, get, get_stream, post_json};

/// 这个 URL 是不是网络地址
pub fn is_remote(url: &str) -> bool {
    let u = url.trim();
    u.starts_with("http://") || u.starts_with("https://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_https_with_default_and_explicit_port() {
        assert_eq!(
            split_url("https://example.com/a/b.png").unwrap(),
            (true, "example.com".to_string(), 443, "/a/b.png".to_string())
        );
        assert_eq!(
            split_url("http://127.0.0.1:36677/upload").unwrap(),
            (false, "127.0.0.1".to_string(), 36677, "/upload".to_string())
        );
        // 没有路径时补 `/`
        assert_eq!(
            split_url("http://localhost:36677").unwrap(),
            (false, "localhost".to_string(), 36677, "/".to_string())
        );
    }

    #[test]
    fn rejects_other_schemes() {
        assert!(split_url("file:///C:/a.png").is_err());
        assert!(split_url("data:image/png;base64,xx").is_err());
        assert!(split_url("https://").is_err());
    }

    #[test]
    fn remote_detection() {
        assert!(is_remote("https://a/b.png"));
        assert!(is_remote("  http://a/b.png"));
        assert!(!is_remote("./a.png"));
        assert!(!is_remote("data:image/png;base64,xx"));
    }
}
