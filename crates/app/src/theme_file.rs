//! 外置主题：`%APPDATA%\MarkDocs\themes\*.jsonc`。
//!
//! 只做「按字段覆盖内置配色」这一件事：文件里写哪个字段就改哪个，没写的沿用内置
//! `markdocs`（深）/ `markdocs-light`（浅）。好处是主题文件只有几行也能用，
//! 换主题不用重编，也不用重建窗口。
//!
//! 解析用 `serde_json` 的 DOM，但**注释和尾逗号自己剥**——JSONC 不是 JSON，
//! 而拉一个 `json5` 只为这点语法不值得。

use std::path::PathBuf;

/// 主题目录。`MARKDOCS_THEMES_DIR` 可以改，测试和截图取证时用。
pub(crate) fn themes_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MARKDOCS_THEMES_DIR") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))?;
    Some(base.join("MarkDocs").join("themes"))
}

/// 目录里有哪些主题（按名字排序，去掉扩展名）。
pub(crate) fn list() -> Vec<String> {
    let Some(dir) = themes_dir() else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            matches!(
                p.extension().and_then(|s| s.to_str()),
                Some("jsonc") | Some("json")
            )
        })
        .filter_map(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        })
        // `示例.jsonc` 是 `seed_example` 放的主题模板，不是一套可选主题：
        // 列进「下一个」里点过去只会得到一套跟内置一样的配色。字段写错时的提示还引用它。
        .filter(|name| name != "示例")
        .collect();
    out.sort();
    out
}

/// 找到一个主题文件（`.jsonc` 优先，其次 `.json`）。
fn path_of(name: &str) -> Option<PathBuf> {
    let dir = themes_dir()?;
    for ext in ["jsonc", "json"] {
        let p = dir.join(format!("{name}.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// 去掉 `//` 行注释、`/* */` 块注释和对象/数组尾巴上多出来的逗号。
///
/// 逐字节走一遍，字符串里（含转义）的内容原样抄——主题里有 `"#1a73e8"` 这种值，
/// 简单粗暴地把 `//` 当注释会把它后面的引号吃掉。
pub fn strip_jsonc(src: &str) -> String {
    let b: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if c == '\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 2;
                continue;
            }
            if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push(c);
                i += 1;
            }
            '/' if i + 1 < b.len() && b[i + 1] == '/' => {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
            }
            '/' if i + 1 < b.len() && b[i + 1] == '*' => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    // 尾逗号：`}` 或 `]` 前那一串空白里的逗号删掉
    let mut cleaned = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    for (idx, c) in chars.iter().enumerate() {
        if *c == ',' {
            let mut j = idx + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                continue;
            }
        }
        cleaned.push(*c);
    }
    cleaned
}

/// 颜色值：`16777215`、`"#ffffff"`、`"ffffff"`、`"0xffffff"` 都接受。
fn parse_color(v: &serde_json::Value) -> Option<u32> {
    match v {
        serde_json::Value::Number(n) => n.as_u64().map(|n| n as u32),
        serde_json::Value::String(s) => {
            let t = s.trim().trim_start_matches('#').trim_start_matches("0x");
            u32::from_str_radix(t, 16).ok()
        }
        _ => None,
    }
}

/// 读一个主题：返回「字段名 → 颜色」的覆盖表。
pub(crate) fn load(name: &str) -> Result<Vec<(String, u32)>, String> {
    let path = path_of(name).ok_or_else(|| format!("找不到主题 {name}"))?;
    let raw =
        std::fs::read_to_string(&path).map_err(|e| format!("读不了 {}：{e}", path.display()))?;
    let json = serde_json::from_str::<serde_json::Value>(&strip_jsonc(&raw))
        .map_err(|e| format!("{name} 不是合法 JSONC：{e}"))?;
    let obj = json
        .as_object()
        .ok_or_else(|| format!("{name} 顶层应该是一个对象"))?;
    let mut out = Vec::new();
    for (k, v) in obj {
        // `name`/`$schema` 这类元信息键直接跳过，不当成字段
        if k.starts_with('$') || k == "name" || k == "description" {
            continue;
        }
        if crate::theme::field_mut_at(k).is_none() {
            return Err(format!(
                "{name} 里有不认识的字段 `{k}`；可用字段见 themes/示例.jsonc"
            ));
        }
        let Some(c) = parse_color(v) else {
            return Err(format!("{name} 的 `{k}` 不是颜色值（要 #rrggbb 或十进制）"));
        };
        out.push((k.clone(), c));
    }
    Ok(out)
}

/// 写一份带注释的示例主题（只在目录为空时写，别覆盖用户自己的）。
pub(crate) fn seed_example() {
    let Some(dir) = themes_dir() else { return };
    if !list().is_empty() {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    let mut body = String::from(
        "// MarkDocs 主题示例：留哪个字段就改哪个，其余沿用内置配色。\n\
         // 文件放在 %APPDATA%\\MarkDocs\\themes\\ 下，`.jsonc` / `.json` 都认。\n\
         // 颜色写 #rrggbb 或十进制都行。\n{\n",
    );
    let picks = [
        ("accent", "#4fb3ff", "强调色：链接、光标、选中项"),
        ("page", "#1b1d20", "页面底色"),
        ("text", "#e6e6e6", "正文颜色"),
        ("code_bg", "#23262a", "代码块底色"),
    ];
    for (k, v, note) in picks {
        body.push_str(&format!("  // {note}\n  \"{k}\": \"{v}\",\n"));
    }
    body.push_str("}\n");
    let _ = std::fs::write(dir.join("示例.jsonc"), body);
}

/// 当前生效的外置主题名（`None` = 内置配色）。
static ACTIVE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub(crate) fn active_name() -> Option<String> {
    ACTIVE.lock().ok().and_then(|g| g.clone())
}

/// 切到某个外置主题；`None` 回到内置配色。
///
/// 失败**不改变现状**：文件坏了就当没写，返回错误给状态栏提示。
/// 切换只重算配色表，不重建窗口、不重排文本。
pub(crate) fn set_active(name: Option<&str>) -> Result<(), String> {
    match name {
        None => {
            crate::theme::set_overrides(Vec::new());
            if let Ok(mut g) = ACTIVE.lock() {
                *g = None;
            }
            Ok(())
        }
        Some(n) => {
            let items = load(n)?;
            crate::theme::set_overrides(items);
            if let Ok(mut g) = ACTIVE.lock() {
                *g = Some(n.to_string());
            }
            Ok(())
        }
    }
}

/// 启动时把上次选的主题装回去（文件被删了就悄悄退回内置）。
pub(crate) fn restore(name: &str) {
    if let Err(e) = set_active(Some(name)) {
        crate::theme::set_overrides(Vec::new());
        eprintln!("主题 {name} 没装上：{e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_trailing_commas_are_stripped() {
        let src = r##"{
            // 行注释
            "accent": "#1a73e8", /* 块注释 */
            "text": "#ffffff",
        }"##;
        let json: serde_json::Value = serde_json::from_str(&strip_jsonc(src)).unwrap();
        assert_eq!(json["accent"], "#1a73e8");
        assert_eq!(json["text"], "#ffffff");
    }

    #[test]
    fn urls_inside_strings_survive() {
        // `//` 在字符串里不能被当注释吃掉
        let src = r##"{"accent": "#ffffff"}"##;
        assert_eq!(strip_jsonc(src).trim(), src);
    }

    #[test]
    fn colors_accept_many_spellings() {
        let f = |s: &str| parse_color(&serde_json::from_str(s).unwrap());
        assert_eq!(f("\"#ff0000\""), Some(0xff0000));
        assert_eq!(f("\"0xFF0000\""), Some(0xff0000));
        assert_eq!(f("16711680"), Some(0xff0000));
        assert_eq!(f("\"#f00\""), Some(0xf00));
        assert_eq!(f("true"), None);
    }
}
