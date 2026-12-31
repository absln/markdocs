//! 快捷键表：**唯一真相 + 可自定义**。
//!
//! 以前绑定表直接写在 `main.rs` 的 `cx.bind_keys([...])` 里，设置页又抄了一份只读文案，
//! 想改一个键要动两处、还会互相说不上话。现在：
//!
//! - 表在 `BINDS`：一行一个动作，写默认键、分组、文案键、能不能改；
//! - 用户改过的键落 `%APPDATA%\MarkDocs\keymap.txt`（`动作id=键`，一行一条，
//!   可以手改、删行即回默认）；
//! - 启动时 `load()` 读盘 → `bind_all()` 一次注册，设置页和菜单文案都从这张表取。
//!
//! 「单键」口径：每个动作只有一个键串，不做备选键，冲突就提示换一个。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use gpui::{Action, App, KeyBinding};

use crate::*;

/// 一个动作的绑定定义。`action` 是个构造函数：同一份表既能给 `cx.bind_keys`
/// 生成 `KeyBinding`，也能在测试里数条数，不用把动作再列一遍。
pub(crate) struct Bind {
    /// 落盘用的 id（`keymap.txt` 左边那半），改了就丢用户设置，所以别随手动
    pub id: &'static str,
    /// 设置页的分组文案键
    pub group: &'static str,
    /// 设置页/菜单的文案键
    pub label: &'static str,
    /// 默认键（gpui 写法：`ctrl-shift-h`）
    pub default: &'static str,
    /// 能否在设置里改。方向键、回车、Tab、Esc 这些结构键不开放：
    /// 改坏了连「进去改回来」都做不到。
    pub editable: bool,
    action: fn() -> Box<dyn Action>,
}

const fn b(
    id: &'static str,
    group: &'static str,
    label: &'static str,
    default: &'static str,
    editable: bool,
    action: fn() -> Box<dyn Action>,
) -> Bind {
    Bind {
        id,
        group,
        label,
        default,
        editable,
        action,
    }
}

/// 全表。顺序就是设置页里的顺序（分组按第一次出现排）。
pub(crate) const BINDS: &[Bind] = &[
    // ── 文件 ──────────────────────────────────────────────
    b(
        "new_tab",
        "cfg.sc.file",
        "menu.new_tab",
        "ctrl-n",
        true,
        || Box::new(NewTab) as Box<dyn Action>,
    ),
    b("open", "cfg.sc.file", "menu.open", "ctrl-o", true, || {
        Box::new(OpenFile) as Box<dyn Action>
    }),
    b(
        "open_recent",
        "cfg.sc.file",
        "menu.open_recent",
        "ctrl-shift-r",
        true,
        || Box::new(ToggleRecent) as Box<dyn Action>,
    ),
    b("save", "cfg.sc.file", "menu.save", "ctrl-s", true, || {
        Box::new(Save) as Box<dyn Action>
    }),
    b(
        "save_as",
        "cfg.sc.file",
        "menu.save_as",
        "ctrl-shift-s",
        true,
        || Box::new(SaveAs) as Box<dyn Action>,
    ),
    b(
        "rename_file",
        "cfg.sc.file",
        "menu.rename",
        "ctrl-shift-m",
        true,
        || Box::new(RenameFile) as Box<dyn Action>,
    ),
    b(
        "close_tab",
        "cfg.sc.file",
        "menu.close_tab",
        "ctrl-w",
        true,
        || Box::new(CloseTab) as Box<dyn Action>,
    ),
    b(
        "next_tab",
        "cfg.sc.file",
        "cfg.sc.next_tab",
        "ctrl-tab",
        true,
        || Box::new(NextTab) as Box<dyn Action>,
    ),
    b(
        "prev_tab",
        "cfg.sc.file",
        "cfg.sc.prev_tab",
        "ctrl-shift-tab",
        true,
        || Box::new(PrevTab) as Box<dyn Action>,
    ),
    // ── 编辑 ──────────────────────────────────────────────
    b("undo", "cfg.sc.edit", "menu.undo", "ctrl-z", true, || {
        Box::new(Undo) as Box<dyn Action>
    }),
    b("redo", "cfg.sc.edit", "menu.redo", "ctrl-y", true, || {
        Box::new(Redo) as Box<dyn Action>
    }),
    b("find", "cfg.sc.edit", "menu.find", "ctrl-f", true, || {
        Box::new(Find) as Box<dyn Action>
    }),
    b(
        "find_prev",
        "cfg.sc.edit",
        "cfg.sc.find_prev",
        "shift-enter",
        false,
        || Box::new(FindPrev) as Box<dyn Action>,
    ),
    b(
        "replace",
        "cfg.sc.edit",
        "menu.replace",
        "ctrl-h",
        true,
        || Box::new(Replace) as Box<dyn Action>,
    ),
    b(
        "project_replace",
        "cfg.sc.edit",
        "menu.project_replace",
        "ctrl-shift-h",
        true,
        || Box::new(ProjectReplace) as Box<dyn Action>,
    ),
    b(
        "replace_all",
        "cfg.sc.edit",
        "cfg.sc.replace_all",
        "ctrl-enter",
        false,
        || Box::new(ReplaceAll) as Box<dyn Action>,
    ),
    b(
        "select_all",
        "cfg.sc.edit",
        "menu.select_all",
        "ctrl-a",
        true,
        || Box::new(SelectAll) as Box<dyn Action>,
    ),
    b("bold", "cfg.sc.edit", "menu.bold", "ctrl-b", true, || {
        Box::new(ToggleBold) as Box<dyn Action>
    }),
    // ── 剪贴板（gpui 0.3.0 的 Windows 后端不派发这几个键，自己接）──────────
    b("copy", "cfg.sc.clip", "menu.copy", "ctrl-c", true, || {
        Box::new(Copy) as Box<dyn Action>
    }),
    b("cut", "cfg.sc.clip", "menu.cut", "ctrl-x", true, || {
        Box::new(Cut) as Box<dyn Action>
    }),
    b("paste", "cfg.sc.clip", "menu.paste", "ctrl-v", true, || {
        Box::new(Paste) as Box<dyn Action>
    }),
    b(
        "paste_plain",
        "cfg.sc.clip",
        "menu.paste_plain",
        "ctrl-shift-v",
        true,
        || Box::new(PastePlain) as Box<dyn Action>,
    ),
    b(
        "copy_md",
        "cfg.sc.clip",
        "menu.copy_md",
        "ctrl-shift-c",
        true,
        || Box::new(CopyMarkdown) as Box<dyn Action>,
    ),
    // ── 格式（对齐 Typora；和已有键冲突的按「不抢旧键」处理）──────────────
    b(
        "italic",
        "cfg.sc.format",
        "menu.italic",
        "ctrl-i",
        true,
        || Box::new(ToggleItalic) as Box<dyn Action>,
    ),
    b(
        "inline_code",
        "cfg.sc.format",
        "menu.inline_code",
        r"ctrl-shift-`",
        true,
        || Box::new(ToggleInlineCode) as Box<dyn Action>,
    ),
    b(
        "strike",
        "cfg.sc.format",
        "menu.strike",
        "alt-shift-5",
        true,
        || Box::new(ToggleStrike) as Box<dyn Action>,
    ),
    b("link", "cfg.sc.format", "menu.link", "ctrl-k", true, || {
        Box::new(InsertLink) as Box<dyn Action>
    }),
    b("h1", "cfg.sc.format", "menu.h1", "ctrl-1", true, || {
        Box::new(Heading1) as Box<dyn Action>
    }),
    b("h2", "cfg.sc.format", "menu.h2", "ctrl-2", true, || {
        Box::new(Heading2) as Box<dyn Action>
    }),
    b("h3", "cfg.sc.format", "menu.h3", "ctrl-3", true, || {
        Box::new(Heading3) as Box<dyn Action>
    }),
    b("h4", "cfg.sc.format", "menu.h4", "ctrl-4", true, || {
        Box::new(Heading4) as Box<dyn Action>
    }),
    b("h5", "cfg.sc.format", "menu.h5", "ctrl-5", true, || {
        Box::new(Heading5) as Box<dyn Action>
    }),
    b("h6", "cfg.sc.format", "menu.h6", "ctrl-6", true, || {
        Box::new(Heading6) as Box<dyn Action>
    }),
    // `Ctrl+0` / `Ctrl+=` / `Ctrl+-` 已经是「缩放」，这里不抢：
    // 段落与升降级改用 `Ctrl+Alt+…`，用户想在设置页改回 Typora 的键也随时能改
    b(
        "paragraph",
        "cfg.sc.format",
        "menu.paragraph",
        "ctrl-alt-0",
        true,
        || Box::new(Paragraph) as Box<dyn Action>,
    ),
    b(
        "heading_up",
        "cfg.sc.format",
        "menu.heading_up",
        "ctrl-alt-=",
        true,
        || Box::new(HeadingUp) as Box<dyn Action>,
    ),
    b(
        "heading_down",
        "cfg.sc.format",
        "menu.heading_down",
        "ctrl-alt--",
        true,
        || Box::new(HeadingDown) as Box<dyn Action>,
    ),
    b(
        "clear_format",
        "cfg.sc.format",
        "menu.clear_format",
        r"ctrl-\",
        true,
        || Box::new(ClearFormat) as Box<dyn Action>,
    ),
    // ── 选区 ──────────────────────────────────────────────
    b(
        "select_word",
        "cfg.sc.sel",
        "menu.select_word",
        "ctrl-d",
        true,
        || Box::new(SelectWord) as Box<dyn Action>,
    ),
    b(
        "select_line",
        "cfg.sc.sel",
        "menu.select_line",
        "ctrl-l",
        true,
        || Box::new(SelectLine) as Box<dyn Action>,
    ),
    b(
        "select_style",
        "cfg.sc.sel",
        "menu.select_style",
        "ctrl-e",
        true,
        || Box::new(SelectStyle) as Box<dyn Action>,
    ),
    b(
        "select_paragraph",
        "cfg.sc.sel",
        "menu.select_paragraph",
        "ctrl-alt-p",
        true,
        || Box::new(SelectParagraph) as Box<dyn Action>,
    ),
    b(
        "move_block_up",
        "cfg.sc.sel",
        "menu.move_block_up",
        "alt-up",
        true,
        || Box::new(MoveBlockUp) as Box<dyn Action>,
    ),
    b(
        "move_block_down",
        "cfg.sc.sel",
        "menu.move_block_down",
        "alt-down",
        true,
        || Box::new(MoveBlockDown) as Box<dyn Action>,
    ),
    b(
        "move_section_up",
        "cfg.sc.write",
        "menu.move_section_up",
        "ctrl-shift-up",
        true,
        || Box::new(MoveSectionUp) as Box<dyn Action>,
    ),
    b(
        "move_section_down",
        "cfg.sc.write",
        "menu.move_section_down",
        "ctrl-shift-down",
        true,
        || Box::new(MoveSectionDown) as Box<dyn Action>,
    ),
    // ── 写作模式 ──────────────────────────────────────────
    b(
        "focus_mode",
        "cfg.sc.write",
        "menu.focus",
        "f8",
        true,
        || Box::new(FocusMode) as Box<dyn Action>,
    ),
    b(
        "typewriter",
        "cfg.sc.write",
        "menu.typewriter",
        "f9",
        true,
        || Box::new(Typewriter) as Box<dyn Action>,
    ),
    b(
        "zen_mode",
        "cfg.sc.write",
        "menu.zen",
        "ctrl-shift-enter",
        true,
        || Box::new(ZenMode) as Box<dyn Action>,
    ),
    b(
        "fullscreen",
        "cfg.sc.write",
        "menu.fullscreen",
        "f11",
        true,
        || Box::new(Fullscreen) as Box<dyn Action>,
    ),
    b(
        "read_only",
        "cfg.sc.view",
        "menu.readonly",
        "ctrl-shift-y",
        true,
        || Box::new(ToggleReadOnly) as Box<dyn Action>,
    ),
    b(
        "heading_numbers",
        "cfg.sc.view",
        "menu.headnum",
        "ctrl-shift-j",
        true,
        || Box::new(ToggleHeadingNumbers) as Box<dyn Action>,
    ),
    b(
        "palette",
        "cfg.sc.edit",
        "cfg.sc.palette",
        "ctrl-p",
        true,
        || Box::new(TogglePalette) as Box<dyn Action>,
    ),
    // ── 视图 ──────────────────────────────────────────────
    b(
        "commands",
        "cfg.sc.view",
        "menu.commands",
        "ctrl-shift-p",
        true,
        || Box::new(ToggleCommands) as Box<dyn Action>,
    ),
    b(
        "source",
        "cfg.sc.view",
        "menu.source",
        "ctrl-/",
        true,
        || Box::new(ToggleSource) as Box<dyn Action>,
    ),
    b(
        "outline",
        "cfg.sc.view",
        "menu.outline",
        "ctrl-shift-n",
        true,
        || Box::new(ToggleOutline) as Box<dyn Action>,
    ),
    b(
        "outline_filter",
        "cfg.sc.view",
        "cfg.sc.outline_filter",
        "ctrl-shift-l",
        true,
        || Box::new(OutlineFilter) as Box<dyn Action>,
    ),
    b(
        "backlinks",
        "cfg.sc.view",
        "menu.backlinks",
        "ctrl-shift-i",
        true,
        || Box::new(ToggleBacklinks) as Box<dyn Action>,
    ),
    b(
        "export_panel",
        "cfg.sc.view",
        "cfg.sc.export",
        "ctrl-shift-b",
        true,
        || Box::new(ToggleExportPanel) as Box<dyn Action>,
    ),
    b(
        "export_html",
        "cfg.sc.view",
        "cfg.sc.export_html",
        "ctrl-shift-e",
        true,
        || Box::new(ExportHtml) as Box<dyn Action>,
    ),
    b(
        "theme_toggle",
        "cfg.sc.view",
        "menu.theme_toggle",
        "ctrl-t",
        true,
        || Box::new(ToggleTheme) as Box<dyn Action>,
    ),
    b(
        "settings",
        "cfg.sc.view",
        "cfg.title",
        "ctrl-,",
        true,
        || Box::new(OpenSettings) as Box<dyn Action>,
    ),
    b(
        "zoom_in",
        "cfg.sc.view",
        "menu.zoom_in",
        "ctrl-=",
        true,
        || Box::new(ZoomIn) as Box<dyn Action>,
    ),
    b(
        "zoom_out",
        "cfg.sc.view",
        "menu.zoom_out",
        "ctrl--",
        true,
        || Box::new(ZoomOut) as Box<dyn Action>,
    ),
    b(
        "zoom_reset",
        "cfg.sc.view",
        "menu.zoom_reset",
        "ctrl-0",
        true,
        || Box::new(ZoomReset) as Box<dyn Action>,
    ),
    // ── 结构键（不开放改键，但必须一起注册：`clear_key_bindings` 会清空整张表）──
    b("backspace", "cfg.sc.edit", "", "backspace", false, || {
        Box::new(Backspace) as Box<dyn Action>
    }),
    b("delete", "cfg.sc.edit", "", "delete", false, || {
        Box::new(DeleteForward) as Box<dyn Action>
    }),
    b("newline", "cfg.sc.edit", "", "enter", false, || {
        Box::new(InsertNewline) as Box<dyn Action>
    }),
    b("left", "cfg.sc.edit", "", "left", false, || {
        Box::new(MoveLeft) as Box<dyn Action>
    }),
    b("right", "cfg.sc.edit", "", "right", false, || {
        Box::new(MoveRight) as Box<dyn Action>
    }),
    b("up", "cfg.sc.edit", "", "up", false, || {
        Box::new(MoveUp) as Box<dyn Action>
    }),
    b("down", "cfg.sc.edit", "", "down", false, || {
        Box::new(MoveDown) as Box<dyn Action>
    }),
    b(
        "select_left",
        "cfg.sc.edit",
        "",
        "shift-left",
        false,
        || Box::new(SelectLeft) as Box<dyn Action>,
    ),
    b(
        "select_right",
        "cfg.sc.edit",
        "",
        "shift-right",
        false,
        || Box::new(SelectRight) as Box<dyn Action>,
    ),
    b("escape", "cfg.sc.edit", "", "escape", false, || {
        Box::new(Escape) as Box<dyn Action>
    }),
    b("indent", "cfg.sc.edit", "", "tab", false, || {
        Box::new(Indent) as Box<dyn Action>
    }),
    b(
        "insert_table",
        "cfg.sc.format",
        "menu.table_insert",
        "ctrl-shift-t",
        true,
        || Box::new(InsertTable) as Box<dyn Action>,
    ),
    b(
        "quote",
        "cfg.sc.format",
        "menu.quote",
        "ctrl-shift-q",
        true,
        || Box::new(BlockQuote) as Box<dyn Action>,
    ),
    b(
        "bullet",
        "cfg.sc.format",
        "menu.bullet",
        "ctrl-shift-u",
        true,
        || Box::new(BlockBullet) as Box<dyn Action>,
    ),
    b(
        "ordered",
        "cfg.sc.format",
        "menu.ordered",
        "ctrl-shift-o",
        true,
        || Box::new(BlockOrdered) as Box<dyn Action>,
    ),
    b(
        "task",
        "cfg.sc.format",
        "menu.task",
        "ctrl-shift-x",
        true,
        || Box::new(BlockTask) as Box<dyn Action>,
    ),
    b(
        "code_block",
        "cfg.sc.format",
        "menu.code_block",
        "ctrl-shift-k",
        true,
        || Box::new(InsertCodeBlock) as Box<dyn Action>,
    ),
    b(
        "divider",
        "cfg.sc.format",
        "menu.divider",
        "ctrl-shift-d",
        true,
        || Box::new(InsertDivider) as Box<dyn Action>,
    ),
    b("outdent", "cfg.sc.edit", "", "shift-tab", false, || {
        Box::new(Outdent) as Box<dyn Action>
    }),
    b("line_start", "cfg.sc.edit", "", "home", false, || {
        Box::new(LineStart) as Box<dyn Action>
    }),
    b("line_end", "cfg.sc.edit", "", "end", false, || {
        Box::new(LineEnd) as Box<dyn Action>
    }),
    b("doc_start", "cfg.sc.edit", "", "ctrl-home", false, || {
        Box::new(DocStart) as Box<dyn Action>
    }),
    b("doc_end", "cfg.sc.edit", "", "ctrl-end", false, || {
        Box::new(DocEnd) as Box<dyn Action>
    }),
];

/// 用户改过的键：动作 id → 键串。没有条目就是默认值。
fn overrides() -> &'static Mutex<HashMap<&'static str, String>> {
    static OVER: OnceLock<Mutex<HashMap<&'static str, String>>> = OnceLock::new();
    OVER.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `%APPDATA%\MarkDocs\keymap.txt`（`MARKDOCS_KEYMAP_FILE` 可指到别处，测试用）
fn file() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MARKDOCS_KEYMAP_FILE") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))?;
    Some(base.join("MarkDocs").join("keymap.txt"))
}

/// 表里查定义
pub(crate) fn def_of(id: &str) -> Option<&'static Bind> {
    BINDS.iter().find(|b| b.id == id)
}

/// 按 id 造动作，命令面板派发用（和 `bind_all` 共用同一份表）
pub(crate) fn action_of(id: &str) -> Option<Box<dyn Action>> {
    def_of(id).map(|b| (b.action)())
}

/// 某个动作现在用的键串（用户改过就用用户的）
pub(crate) fn keys_of(id: &str) -> String {
    let map = overrides().lock().unwrap();
    match map.get(id) {
        Some(k) => k.clone(),
        None => def_of(id)
            .map(|b| b.default.to_string())
            .unwrap_or_default(),
    }
}

/// 用户改过没有（设置页要不要显示「恢复默认」）
pub(crate) fn is_custom(id: &str) -> bool {
    overrides().lock().unwrap().contains_key(id)
}

/// `ctrl-shift-h` → `Ctrl+Shift+H`。界面上只显示这个。
pub(crate) fn pretty(keys: &str) -> String {
    let mut rest = keys;
    let mut out: Vec<String> = Vec::new();
    // 前缀按我们的写死顺序吃，剩下的整段就是键名（`ctrl--` 吃完剩下 `-`）
    for (tag, name) in [
        ("cmd-", "Cmd"),
        ("win-", "Win"),
        ("ctrl-", "Ctrl"),
        ("alt-", "Alt"),
        ("shift-", "Shift"),
        ("fn-", "Fn"),
    ] {
        if let Some(r) = rest.strip_prefix(tag) {
            out.push(name.to_string());
            rest = r;
            break;
        }
    }
    // 修饰符可能不止一个：继续吃（顺序不敏感，用户手改文件时写反也能认）
    loop {
        let mut ate = false;
        for (tag, name) in [
            ("ctrl-", "Ctrl"),
            ("alt-", "Alt"),
            ("shift-", "Shift"),
            ("cmd-", "Cmd"),
            ("win-", "Win"),
            ("fn-", "Fn"),
        ] {
            if let Some(r) = rest.strip_prefix(tag) {
                if !out.iter().any(|x| x == name) {
                    out.push(name.to_string());
                }
                rest = r;
                ate = true;
                break;
            }
        }
        if !ate {
            break;
        }
    }
    let key = if rest.is_empty() {
        "?"
    } else if rest.chars().count() == 1 {
        // 单字符键统一大写：`/` 没有大小写，`=` `-` 也一样
        let up = rest.to_uppercase();
        return {
            out.push(up);
            out.join("+")
        };
    } else {
        match rest {
            "escape" => "Esc",
            "return" | "enter" => "Enter",
            "tab" => "Tab",
            "backspace" => "Backspace",
            "delete" => "Delete",
            "space" => "Space",
            "left" => "←",
            "right" => "→",
            "up" => "↑",
            "down" => "↓",
            "home" => "Home",
            "end" => "End",
            other => other,
        }
    };
    out.push(key.to_string());
    out.join("+")
}

/// 键串本身是否像样：必须有 Ctrl / Alt / Cmd 之一，且键名非空。
/// 裸字母会把打字吃掉，所以不接。
pub(crate) fn acceptable(keys: &str) -> bool {
    let has_mod = keys.starts_with("ctrl-")
        || keys.starts_with("alt-")
        || keys.starts_with("cmd-")
        || keys.starts_with("win-")
        || keys.contains("-ctrl-")
        || keys.contains("-alt-");
    if !has_mod {
        return false;
    }
    // 只剩修饰符（`ctrl-` 后面没有任何键）不算
    let body = keys
        .rsplit_once('-')
        .map(|(_, k)| k)
        .unwrap_or(keys)
        .trim_start_matches('-');
    !body.is_empty() || keys.ends_with("--")
}

/// 从一次按键事件里拼键串。纯修饰键按下（只按了 Ctrl）返回 None。
pub(crate) fn from_keystroke(k: &gpui::Keystroke) -> Option<String> {
    use gpui::Modifiers;
    let key = k.key.as_str();
    // 只按修饰键时 Windows 也会给一次 key_down，键名就是修饰键本身
    if matches!(
        key,
        "control" | "ctrl" | "alt" | "shift" | "cmd" | "super" | "win" | "meta" | "fn" | ""
    ) {
        return None;
    }
    let m: Modifiers = k.modifiers;
    let mut s = String::new();
    if m.platform {
        s.push_str("cmd-");
    }
    if m.control {
        s.push_str("ctrl-");
    }
    if m.alt {
        s.push_str("alt-");
    }
    if m.shift {
        s.push_str("shift-");
    }
    // 单字符键统一小写（`H` → `h`），和默认表口径一致
    let name = if key.chars().count() == 1 {
        key.to_lowercase()
    } else {
        key.to_string()
    };
    s.push_str(&name);
    Some(s)
}

/// 这个键被谁占着（`except` 是正在改的那个动作，自己不算冲突）
pub(crate) fn conflict(keys: &str, except: Option<&str>) -> Option<&'static Bind> {
    BINDS
        .iter()
        .find(|b| Some(b.id) != except && keys_of(b.id).eq_ignore_ascii_case(keys))
}

/// 改一个键。冲突返回占位的动作名（中文，直接给界面用）。
pub(crate) fn set(id: &str, keys: &str) -> Result<(), String> {
    let Some(def) = def_of(id) else {
        return Err(format!("未知动作：{id}"));
    };
    if !def.editable {
        return Err(i18n::t("cfg.sc.need_mod").to_string());
    }
    if !acceptable(keys) {
        return Err(i18n::t("cfg.sc.need_mod").to_string());
    }
    if let Some(other) = conflict(keys, Some(id)) {
        return Err(i18n::fill2(
            i18n::t("cfg.sc.taken"),
            &pretty(keys),
            i18n::t(other.label),
        ));
    }
    let mut map = overrides().lock().unwrap();
    if keys.eq_ignore_ascii_case(def.default) {
        map.remove(def.id);
    } else {
        map.insert(def.id, keys.to_string());
    }
    save_locked(&map);
    Ok(())
}

/// 恢复一个动作的默认键
pub(crate) fn reset(id: &str) {
    let mut map = overrides().lock().unwrap();
    map.remove(id);
    save_locked(&map);
}

/// 全部恢复默认
pub(crate) fn reset_all() {
    let mut map = overrides().lock().unwrap();
    map.clear();
    save_locked(&map);
}

fn save_locked(map: &HashMap<&'static str, String>) {
    let Some(p) = file() else {
        return;
    };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&p, render(map));
}

/// 落盘文本：`id=键` 一行一条，id 升序（方便人看和 diff）
pub(crate) fn render(map: &HashMap<&'static str, String>) -> String {
    let mut ids: Vec<&&'static str> = map.keys().collect();
    ids.sort();
    ids.into_iter()
        .map(|id| format!("{id}={}\n", map[*id]))
        .collect()
}

/// 解析落盘文本：认不出的 id / 不合法的键直接丢（最差回到默认，不会把整表读坏）
pub(crate) fn parse(text: &str) -> HashMap<&'static str, String> {
    let mut out: HashMap<&'static str, String> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((id, keys)) = line.split_once('=') else {
            continue;
        };
        let (id, keys) = (id.trim(), keys.trim());
        let Some(b) = def_of(id) else {
            continue;
        };
        if !b.editable || !acceptable(keys) {
            continue;
        }
        if keys.eq_ignore_ascii_case(b.default) {
            continue;
        }
        out.insert(b.id, keys.to_string());
    }
    out
}

/// 启动时读一次盘
pub(crate) fn load() {
    let Some(p) = file() else {
        return;
    };
    let loaded = read_file(&p);
    *overrides().lock().unwrap() = loaded;
}

fn read_file(p: &Path) -> HashMap<&'static str, String> {
    match std::fs::read_to_string(p) {
        Ok(text) => parse(&text),
        Err(_) => HashMap::new(),
    }
}

/// 用当前表注册全部绑定。改键后要重新调一次（`clear_key_bindings` 会清空，
/// 所以必须整表重绑，不能只绑改的那一个）。
pub(crate) fn bind_all(cx: &mut App) {
    let mut list = Vec::with_capacity(BINDS.len());
    for bind in BINDS {
        let keys = keys_of(bind.id);
        // 用户手改坏了（gpui 解析不了）就退回默认，别让这个动作彻底没键
        let parsed = KeyBinding::load(&keys, (bind.action)(), None, false, None, cx)
            .or_else(|_| KeyBinding::load(bind.default, (bind.action)(), None, false, None, cx));
        if let Ok(kb) = parsed {
            list.push(kb);
        }
    }
    // 写死别名：不进设置页、不受改键影响；用户把同一个键派给别的动作时让位
    {
        let map = overrides().lock().unwrap().clone();
        for keys in ALIASES {
            if map.values().any(|k| k.eq_ignore_ascii_case(keys)) {
                continue;
            }
            if let Ok(kb) = KeyBinding::load(keys, Box::new(Redo), None, false, None, cx) {
                list.push(kb);
            }
        }
    }
    cx.clear_key_bindings();
    cx.bind_keys(list);
}

/// 重做的固定别名键，不进设置页、不占默认键的位置。
const ALIASES: &[&str] = &["ctrl-shift-z"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sane() {
        let mut ids = std::collections::HashSet::new();
        for b in BINDS {
            assert!(ids.insert(b.id), "{} 重复", b.id);
            assert!(!b.default.is_empty(), "{} 没有默认键", b.id);
            assert!(!i18n::t(b.group).is_empty(), "{} 缺分组文案", b.group);
            if b.editable {
                assert!(!b.label.is_empty(), "{} 没有文案键", b.id);
                assert_ne!(i18n::t(b.label), "?", "{} 的文案键不存在", b.label);
            }
        }
    }

    /// 别名键不能和表里的默认键相同，否则按一下会触发两个动作
    #[test]
    fn aliases_do_not_collide_with_defaults() {
        for a in ALIASES {
            assert!(
                BINDS.iter().all(|b| !b.default.eq_ignore_ascii_case(a)),
                "别名 {a} 与表内默认键相同"
            );
        }
    }

    /// 默认键本身不能互相撞（撞了就是「按一下两个动作要执行」的老 bug）
    #[test]
    fn defaults_do_not_collide() {
        for (i, a) in BINDS.iter().enumerate() {
            for b in &BINDS[i + 1..] {
                assert_ne!(
                    a.default.to_ascii_lowercase(),
                    b.default.to_ascii_lowercase(),
                    "{} 与 {} 默认键相同（{}）",
                    a.id,
                    b.id,
                    a.default
                );
            }
        }
    }

    #[test]
    fn pretty_reads_back() {
        assert_eq!(pretty("ctrl-shift-h"), "Ctrl+Shift+H");
        assert_eq!(pretty("ctrl-f"), "Ctrl+F");
        assert_eq!(pretty("ctrl-/"), "Ctrl+/");
        assert_eq!(pretty("ctrl--"), "Ctrl+-");
        assert_eq!(pretty("ctrl-="), "Ctrl+=");
        assert_eq!(pretty("ctrl-0"), "Ctrl+0");
        assert_eq!(pretty("ctrl-tab"), "Ctrl+Tab");
        assert_eq!(pretty("shift-enter"), "Shift+Enter");
    }

    #[test]
    fn only_modified_keys_accepted() {
        assert!(acceptable("ctrl-shift-h"));
        assert!(acceptable("alt-x"));
        assert!(!acceptable("h"));
        assert!(!acceptable("shift-h")); // 只有 Shift 等于大写字母，会吃掉打字
        assert!(!acceptable("ctrl-"));
    }

    #[test]
    fn parse_skips_junk_and_roundtrips() {
        let text = "\
# 注释
new_tab=ctrl-shift-n
save=ctrl-k
nonsense=ctrl-q
zoom_in=ctrl-= 
open_recent=shift-r
";
        let map = parse(text);
        assert_eq!(map.len(), 2);
        assert_eq!(map.get("new_tab").map(String::as_str), Some("ctrl-shift-n"));
        assert_eq!(map.get("save").map(String::as_str), Some("ctrl-k"));
        let again = parse(&render(&map));
        assert_eq!(again, map);
    }

    #[test]
    fn conflict_finds_the_owner() {
        // 不碰全局状态：直接查默认表
        let owner = conflict("ctrl-s", None).expect("ctrl-s 是「保存」");
        assert_eq!(owner.id, "save");
        // 改「保存」自己时不算冲突
        assert!(conflict("ctrl-s", Some("save")).is_none());
    }
}
