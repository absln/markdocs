//! PicGo 图床上传：把文档里的本地图片传到图床，把链接换回远程 URL。
//!
//! 安全口径（别放宽）：
//! - 只认 `http://` + **回环地址**（127.0.0.1 / localhost / [::1]）。PicGo 的 HTTP 服务
//!   只该监听本机；如果配置里写了个公网地址，那就是把本地文件往陌生机器上送，必须拒。
//! - `localhost` 一律归一到 `127.0.0.1`：本机 hosts 被改过时 localhost 可能指到别处。
//! - 先探活再上传：PicGo 没开时不要一张张试，直接给一句人话。
//! - 任何一步失败都不改文档：本地路径原样留着，绝不留下半死不活的链接。

use std::path::Path;

/// PicGo 默认端口（应用里「PicGo-Server」默认 36677）
pub const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:36677";

/// 配置来源：环境变量 `MARKDOCS_PICGO` → `ui.txt` 的 `picgo=` → 默认值
pub fn endpoint() -> String {
    if let Ok(v) = std::env::var("MARKDOCS_PICGO") {
        if let Ok(n) = normalize(&v) {
            return n;
        }
    }
    if let Some(ui) = crate::persist::ui_file() {
        if let Ok(text) = std::fs::read_to_string(ui) {
            for line in text.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    if k.trim() == "picgo" {
                        if let Ok(n) = normalize(v.trim()) {
                            return n;
                        }
                    }
                }
            }
        }
    }
    DEFAULT_ENDPOINT.to_string()
}

/// 校验并归一：只留「http + 回环」。返回不带结尾斜杠的基地址。
pub fn normalize(raw: &str) -> Result<String, String> {
    let raw = raw.trim().trim_end_matches('/');
    let Some(rest) = raw.strip_prefix("http://") else {
        return Err("只支持 http://（PicGo 是本机 HTTP 服务）".to_string());
    };
    let authority = rest.split('/').next().unwrap_or("");
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => (h, Some(p)),
        _ => (authority, None),
    };
    let host_norm = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    let host_norm = match host_norm.as_str() {
        "localhost" => "127.0.0.1".to_string(),
        other => other.to_string(),
    };
    let loopback =
        matches!(host_norm.as_str(), "127.0.0.1" | "::1") || host_norm.starts_with("127.");
    if !loopback {
        return Err(format!(
            "只允许本机回环地址（127.0.0.1 / localhost / [::1]），不接受 {host}"
        ));
    }
    Ok(match port {
        Some(p) => format!("http://{host_norm}:{p}"),
        None => format!("http://{host_norm}"),
    })
}

/// 探活：PicGo 起没起。任何 HTTP 响应都算「活着」，连不上才算没起。
pub fn probe(ep: &str) -> Result<(), String> {
    let ep = normalize(ep)?;
    if crate::net::alive(&ep, 1200) {
        Ok(())
    } else {
        Err(format!("{ep} 没有响应（PicGo 开了吗？）"))
    }
}

/// 上传一张图，返回图床给的 URL。
pub fn upload(ep: &str, path: &Path) -> Result<String, String> {
    let ep = normalize(ep)?;
    if !path.is_file() {
        return Err(format!("文件不存在：{}", path.display()));
    }
    // PicGo 的 server 接口：POST /upload，body {"list": ["<绝对路径>", ...]}
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let body = serde_json::json!({ "list": [abs_to_string(&abs)] }).to_string();
    let bytes = crate::net::post_json(&format!("{ep}/upload"), &body, 30_000)?;
    let text = String::from_utf8_lossy(&bytes);
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| format!("PicGo 返回的不是 JSON：{}", clip(&text)))?;
    if v.get("success").and_then(|b| b.as_bool()) == Some(false) {
        let msg = v
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("PicGo 说失败了");
        return Err(msg.to_string());
    }
    let url = v
        .get("result")
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
        .and_then(|u| u.as_str())
        .ok_or_else(|| format!("PicGo 没给图片地址：{}", clip(&text)))?;
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("PicGo 给的不是 http 地址：{url}"));
    }
    Ok(url.to_string())
}

fn abs_to_string(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn clip(s: &str) -> String {
    let mut out: String = s.chars().take(120).collect();
    if s.chars().count() > 120 {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_loopback_and_normalizes_localhost() {
        assert_eq!(
            normalize("http://localhost:36677").unwrap(),
            "http://127.0.0.1:36677"
        );
        assert_eq!(
            normalize("http://127.0.0.1:36677/").unwrap(),
            "http://127.0.0.1:36677"
        );
        assert_eq!(
            normalize("  http://[::1]:36677  ").unwrap(),
            "http://::1:36677"
        );
        assert_eq!(
            normalize("http://127.5.5.5:9999").unwrap(),
            "http://127.5.5.5:9999"
        );
    }

    #[test]
    fn rejects_non_loopback_and_https() {
        assert!(normalize("https://127.0.0.1:36677").is_err(), "https 不收");
        assert!(
            normalize("http://192.168.1.9:36677").is_err(),
            "局域网地址不收"
        );
        assert!(
            normalize("http://picgo.example.com:36677").is_err(),
            "域名不收"
        );
        assert!(normalize("127.0.0.1:36677").is_err(), "没有 scheme 不收");
    }
}
