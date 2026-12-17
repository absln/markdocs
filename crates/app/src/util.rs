//! 视图层小工具：示例稿、percent-encoding。

pub(crate) fn sample_document() -> String {
    r#"# MarkDocs

一个用 Rust 与 GPUI 写的原生 Markdown 编辑器原型。

## 它验证了什么

- 文档模型与渲染分离：**Markdown 只是序列化格式**
- 段落级排版缓存：改一个字只重排一个段落
- 三套偏移量互转：UTF-8、UTF-16、字素簇
- 中文输入法直接可用

## 试试看

在这里打字，按 `Ctrl+B` 加粗，按回车分段。
中文输入符（拼音候选窗）应该出现在光标下方。
"#
    .to_string()
}

/// 最小 percent-encoding：只给 mailto 的 subject 用。
///
/// 不用第三方 crate 是因为这里只需要「把非约安字符转成 %XX」这一条规则；
/// 空格按 `%20` 而不是 `+`，邮件客户端的 subject 解析对 `+` 并不统一。
pub(crate) fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

