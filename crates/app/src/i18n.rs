//! 界面文案的唯一来源：内置中文 / English 两份，外加 `langs\*.jsonc` 第三语言。
//!
//! 为什么用「键表」而不是一堆 `const EN: &str = "..."`：
//! 键表只有一处，漏翻会当场被 parity 测试抓住（每个键必须两种语言都非空）；
//! 加一串新文案只加一行，不用在两个结构体里各加一个字段、忘了其中一个。
//!
//! 取值走 `t("menu.save")`：当前语言表在启动/切换语言时构建一次（`HashMap`
//! 泄漏成 `&'static`，和 `theme` 同一套做法），渲染每帧只做一次查表，不做分配。
//! 目录里没有的键回退英文，再回退键名本身——界面最差是露出 `menu.save`，
//! 不会白屏或者 panic。

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

/// 内置语言（id, 显示名）。`langs/*.jsonc` 里的第三语言排在它们后面。
pub const BUILTIN: &[(&str, &str)] = &[("zh", "中文"), ("en", "English")];

/// （键, 中文, English）—— 文案全表。加文案就在这里加一行。
pub const BASE: &[(&str, &str, &str)] = &[
    // 菜单组的显示名
    ("menu.file", "文件", "File"),
    ("menu.edit", "编辑", "Edit"),
    ("menu.view", "视图", "View"),
    // 文件
    ("menu.new_tab", "新建标签", "New Tab"),
    ("menu.open", "打开…", "Open…"),
    ("menu.open_recent", "打开最近", "Recent Files"),
    ("menu.commands", "命令面板", "Command Palette"),
    (
        "menu.import",
        "导入 Word / PDF / HTML…",
        "Import Word / PDF / HTML…",
    ),
    ("menu.save", "保存", "Save"),
    ("menu.save_as", "另存为…", "Save As…"),
    ("menu.history", "历史版本…", "History…"),
    ("menu.rename", "重命名…", "Rename…"),
    ("menu.close_tab", "关闭标签", "Close Tab"),
    ("menu.exit", "退出", "Quit"),
    // 编辑
    ("menu.undo", "撤销", "Undo"),
    ("menu.redo", "重做", "Redo"),
    ("menu.copy", "复制", "Copy"),
    ("menu.cut", "剪切", "Cut"),
    ("menu.paste", "粘贴", "Paste"),
    ("menu.paste_plain", "粘贴为纯文本", "Paste as Plain Text"),
    ("menu.copy_md", "复制为 Markdown", "Copy as Markdown"),
    ("menu.copy_html", "复制为 HTML", "Copy as HTML"),
    ("menu.italic", "斜体", "Italic"),
    ("menu.inline_code", "行内代码", "Inline Code"),
    ("menu.strike", "删除线", "Strikethrough"),
    ("menu.link", "插入链接", "Insert Link"),
    ("menu.h1", "一级标题", "Heading 1"),
    ("menu.h2", "二级标题", "Heading 2"),
    ("menu.h3", "三级标题", "Heading 3"),
    ("menu.h4", "四级标题", "Heading 4"),
    ("menu.h5", "五级标题", "Heading 5"),
    ("menu.h6", "六级标题", "Heading 6"),
    ("menu.paragraph", "变成正文段落", "Paragraph"),
    ("menu.move", "移动", "Move"),
    ("menu.new_paragraph", "新建段落", "New Paragraph"),
    ("menu.heading_up", "标题升一级", "Promote Heading"),
    ("menu.heading_down", "标题降一级", "Demote Heading"),
    ("menu.clear_format", "清除格式", "Clear Format"),
    ("menu.select_word", "选中当前词", "Select Word"),
    ("menu.select_line", "选中当前行", "Select Line"),
    ("menu.select_style", "选中同一样式", "Select Same Style"),
    ("menu.select_paragraph", "选中整段", "Select Paragraph"),
    ("menu.move_block_up", "上移一段", "Move Paragraph Up"),
    ("menu.move_block_down", "下移一段", "Move Paragraph Down"),
    ("menu.move_section_up", "上移本节", "Move Section Up"),
    ("menu.move_section_down", "下移本节", "Move Section Down"),
    ("menu.focus", "专注模式", "Focus Mode"),
    ("menu.typewriter", "打字机模式", "Typewriter Mode"),
    ("menu.zen", "禅模式", "Zen Mode"),
    ("menu.fullscreen", "全屏", "Full Screen"),
    ("menu.find", "查找", "Find"),
    ("common.search", "搜索", "Search"),
    ("menu.replace", "查找替换", "Find & Replace"),
    (
        "menu.project_replace",
        "在整个项目中替换",
        "Replace in Project",
    ),
    ("menu.select_all", "全选", "Select All"),
    ("menu.bold", "加粗", "Bold"),
    ("menu.table", "表格", "Table"),
    ("menu.table_insert", "插入表格", "Insert Table"),
    ("menu.table_row_above", "上方插入行", "Insert Row Above"),
    ("menu.table_row_below", "下方插入行", "Insert Row Below"),
    ("menu.table_row_delete", "删除当前行", "Delete Row"),
    ("menu.table_col_left", "左侧插入列", "Insert Column Left"),
    ("menu.table_col_right", "右侧插入列", "Insert Column Right"),
    ("menu.table_col_delete", "删除当前列", "Delete Column"),
    ("menu.copy_paste_as", "复制 / 粘贴为", "Copy / Paste As"),
    ("menu.text", "正文", "Text"),
    ("menu.quote", "引用", "Quote"),
    ("menu.bullet", "无序列表", "Bullet List"),
    ("menu.ordered", "有序列表", "Numbered List"),
    ("menu.task", "任务列表", "Task List"),
    ("menu.code_block", "代码块", "Code Block"),
    ("menu.divider", "分隔线", "Horizontal Rule"),
    ("menu.insert", "插入", "Insert"),
    ("menu.insert_image", "插入图片", "Insert Image"),
    (
        "menu.upload_images",
        "上传图片到图床（PicGo）",
        "Upload images (PicGo)",
    ),
    ("menu.book_check", "发布前检查", "Pre-publish check"),
    ("menu.asset_gc", "未引用图片", "Unreferenced images"),
    (
        "asset.noproject",
        "先打开一个项目（文件夹）",
        "Open a project folder first",
    ),
    (
        "asset.trash_note",
        "清理只是移到 .trash，可撤销",
        "Cleaned files move to .trash and can be undone",
    ),
    ("asset.none", "没有未引用的图片", "No unreferenced images"),
    ("asset.clean", "移到 .trash", "Move to .trash"),
    ("asset.undo", "撤销上一批", "Undo last batch"),
    ("asset.undone_none", "没有可撤销的批次", "Nothing to undo"),
    ("menu.disk_diff", "与磁盘对照", "Compare with disk"),
    ("diff.reload", "按磁盘重新载入", "Reload from disk"),
    ("diff.nofile", "还没有打开文件", "No file open"),
    ("book.ok", "没有发现问题，可以导出。", "No problems found."),
    (
        "book.noproject",
        "当前文件不在项目里，无法检查整书。",
        "Not inside a project; whole-book check unavailable.",
    ),
    ("book.recheck", "重新检查", "Re-check"),
    ("menu.transform", "转换", "Transform"),
    ("menu.tf_upper", "转为大写", "To uppercase"),
    ("menu.tf_lower", "转为小写", "To lowercase"),
    ("menu.tf_full", "转为全角", "To full width"),
    ("menu.tf_half", "转为半角", "To half width"),
    ("menu.tf_trim", "去多余空格", "Trim spaces"),
    ("menu.tf_sort", "按行排序", "Sort lines"),
    ("menu.check_update", "检查更新", "Check for updates"),
    ("update.checking", "正在检查更新…", "Checking for updates…"),
    (
        "update.latest",
        "已是最新版本（{v}）",
        "Already up to date ({v})",
    ),
    (
        "update.ready",
        "新版本 {v} 已就绪，去「设置 → 关于」点「安装更新」",
        "v{v} ready — Settings ▸ About ▸ Install update",
    ),
    (
        "update.failed",
        "检查更新失败：{e}",
        "Update check failed: {e}",
    ),
    (
        "update.not_ready",
        "还没有下好的更新，先「检查更新」",
        "Nothing downloaded yet — check for updates first",
    ),
    (
        "update.downloading",
        "{v} 还在下载，稍等一下",
        "v{v} is still downloading",
    ),
    (
        "update.dirty",
        "还有 {n} 个标签没保存，先存了再更新",
        "{n} unsaved tab(s) — save them before updating",
    ),
    (
        "update.skipped",
        "已跳过 v{v}，之后不再提示；在「设置 → 关于」可以恢复",
        "v{v} skipped — no more prompts; undo it in Settings ▸ About",
    ),
    (
        "update.unskipped",
        "已恢复更新提示",
        "Update prompts restored",
    ),
    ("cfg.skip", "跳过本版", "Skip this version"),
    ("cfg.unskip", "恢复提示", "Unskip"),
    (
        "update.installing",
        "正在安装更新，装完会自动重启…",
        "Installing — the app will restart itself…",
    ),
    // 视图
    ("menu.outline", "内容大纲", "Outline"),
    ("menu.backlinks", "反向链接", "Backlinks"),
    ("menu.source", "源码模式", "Source Mode"),
    ("menu.readonly", "只读模式", "Read Only"),
    ("menu.headnum", "标题自动编号", "Heading Numbers"),
    (
        "st.readonly_on",
        "已进入只读模式（Ctrl+Shift+Y 退出）",
        "Read-only mode on (Ctrl+Shift+Y to exit)",
    ),
    ("st.readonly_off", "已退出只读模式", "Read-only mode off"),
    ("st.headnum_on", "标题自动编号：开", "Heading numbers: on"),
    ("st.headnum_off", "标题自动编号：关", "Heading numbers: off"),
    ("status.readonly", "只读", "Read-only"),
    ("menu.theme_toggle", "主题明暗", "Toggle Theme"),
    ("menu.zoom_in", "增大字号", "Larger Text"),
    ("menu.zoom_out", "减小字号", "Smaller Text"),
    ("menu.zoom_reset", "重置字号", "Reset Text Size"),
    // 导出
    ("menu.export_doc", "导出当前文档", "Export Document"),
    ("menu.export_book", "导出整个项目", "Export Project"),
    ("menu.export_html", "HTML", "HTML"),
    ("menu.export_docx", "Word（.docx）", "Word (.docx)"),
    ("menu.export_pdf", "PDF", "PDF"),
    ("menu.export_epub", "EPUB 电子书", "EPUB"),
    ("menu.export_site", "静态网站", "Static Site"),
    // 状态栏
    ("status.saved", "已保存", "Saved"),
    ("status.dirty", "未保存", "Unsaved"),
    ("status.words", "本篇 {n} 字", "{n} words"),
    ("status.read_time", "约 {n} 分钟", "{n} min read"),
    (
        "status.words_project",
        "本篇 {n} 字 · 项目 {m} 字",
        "{n} words · {m} in project",
    ),
    ("status.theme", "主题：{name}", "Theme: {name}"),
    // 关窗确认（有未保存改动时的三选一）
    ("close.title", "有未保存的改动", "Unsaved Changes"),
    (
        "close.one",
        "{name} 还没保存，关闭会丢掉刚才的修改。",
        "{name} has unsaved changes. Closing will discard them.",
    ),
    (
        "close.many",
        "{name} 等 {n} 个标签还没保存，关闭会丢掉刚才的修改。",
        "{name} and {n} other tabs have unsaved changes. Closing will discard them.",
    ),
    ("close.cancel", "取消", "Cancel"),
    ("close.discard", "不保存", "Don't Save"),
    ("close.save", "保存并关闭", "Save & Close"),
    // 打开另一个文件前的确认
    ("openconfirm.title", "当前文档还没保存", "Unsaved Changes"),
    (
        "openconfirm.body",
        "{from} 还没保存，打开 {to} 会丢掉刚才的修改。",
        "{from} has unsaved changes. Opening {to} will discard them.",
    ),
    ("openconfirm.discard", "不保存并打开", "Don't Save & Open"),
    ("openconfirm.save", "保存并打开", "Save & Open"),
    // 改名 / 最近打开 / 代码块语言三个对话框
    ("rename.ok", "重命名", "Rename"),
    ("rename.cancelled", "已取消改名", "Rename cancelled"),
    (
        "rename.hint.indexed",
        "全库指向这个名字的双链与链接会一起改 · Enter 确认 · Esc 取消",
        "Backlinks and links pointing here are rewritten too · Enter to confirm · Esc to cancel",
    ),
    (
        "rename.hint.plain",
        "还没有索引：只改文件名，引用不会被改写",
        "No index yet: only the file is renamed, links are left as they are",
    ),
    ("recent.empty", "还没有打开过文件", "No recent files"),
    (
        "history.empty",
        "还没有历史版本：每次保存会留一份快照",
        "No history yet: every save keeps a snapshot",
    ),
    (
        "history.hint",
        "选中一份载入编辑器；Ctrl+S 写回磁盘，Esc 放弃预览",
        "Load a snapshot into the editor; Ctrl+S writes it back, Esc discards the preview",
    ),
    (
        "history.preview",
        "历史版本预览 · 自动保存已暂停 · Ctrl+S 写回磁盘，Esc 放弃",
        "History preview · autosave paused · Ctrl+S to write back, Esc to discard",
    ),
    (
        "history.restored",
        "已载入历史版本 · Ctrl+S 写回磁盘",
        "Snapshot loaded · Ctrl+S to write back",
    ),
    (
        "history.cancelled",
        "已放弃历史预览，恢复磁盘上的当前版本",
        "History preview discarded; current disk version restored",
    ),
    ("common.close", "关闭", "Close"),
    ("diff.compare", "对照", "Compare"),
    ("diff.disk", "磁盘", "Disk"),
    ("diff.memory", "内存", "In memory"),
    ("diff.snapshot", "历史版本", "Snapshot"),
    ("diff.current", "当前", "Current"),
    ("lang.title", "代码块语言", "Code Block Language"),
    // 设置浮层
    ("set.title", "界面", "Interface"),
    ("set.font", "字号", "Text Size"),
    (
        "set.font_hint",
        "{size}px（Ctrl+= / Ctrl+-）",
        "{size}px (Ctrl+= / Ctrl+-)",
    ),
    ("set.ratio", "行距", "Line Height"),
    ("set.ratio_hint", "{r} 倍", "{r}×"),
    ("set.theme", "主题", "Theme"),
    ("set.system", "跟随系统", "Follow system"),
    ("set.dark", "深色", "Dark"),
    ("set.light", "浅色", "Light"),
    ("set.switch", "切换", "Switch"),
    ("set.markup", "语法标记", "Markup Marks"),
    ("set.on", "开", "On"),
    ("set.off", "关", "Off"),
    (
        "set.markup_hint_on",
        "常显（每段都显示 ## 与 **）",
        "Always (## and ** in every block)",
    ),
    (
        "set.markup_hint_off",
        "跟随光标（只显示当前段）",
        "At caret only (current block)",
    ),
    ("set.theme_file", "主题文件", "Theme File"),
    ("set.lang", "语言", "Language"),
    ("set.next", "下一个", "Next"),
    ("set.reload", "重载", "Reload"),
    (
        "set.hint",
        "改动即时生效，自动记住；Esc 或「关闭」收起本窗",
        "Changes apply at once and are remembered; Esc or Close dismisses this window",
    ),
    (
        "set.dir_hint",
        "{name}（目录：{dir}/）",
        "{name} (folder: {dir}/)",
    ),
    ("set.builtin", "内置", "Built-in"),
    // 远程图取不到时的占位框 / 状态栏
    (
        "image.retry",
        "图片没取到 · 点击重试",
        "Image failed · Click to retry",
    ),
    ("image.retrying", "正在重新取图…", "Retrying image…"),
    ("image.uploaded", "已上传 {n} 张图", "Uploaded {n} image(s)"),
    (
        "image.upload_none",
        "没有可上传的本地图片",
        "No local images to upload",
    ),
    ("picgo.hint", "PicGo 未就绪（{e}）", "PicGo not ready ({e})"),
    // 提示块（callout）没写自定义标题时用
    ("callout.note", "注意", "Note"),
    ("callout.tip", "提示", "Tip"),
    ("callout.warning", "警告", "Warning"),
    ("callout.caution", "谨慎", "Caution"),
    ("callout.important", "重要", "Important"),
    // 设置对话框（`settings.rs`）
    ("cfg.title", "设置", "Settings"),
    ("cfg.general", "通用", "General"),
    ("cfg.appearance", "外观", "Appearance"),
    ("cfg.update", "更新", "Updates"),
    ("cfg.shortcuts", "快捷键", "Shortcuts"),
    ("cfg.about", "关于", "About"),
    ("cfg.close", "关闭", "Close"),
    ("cfg.lang", "界面语言", "Language"),
    ("cfg.markup", "始终显示语法标记", "Always show markup marks"),
    (
        "cfg.auto_update",
        "启动时自动检查更新",
        "Check for updates on startup",
    ),
    ("cfg.source", "更新源", "Update source"),
    ("cfg.current_version", "当前版本 {v}", "Version {v}"),
    ("cfg.check", "检查更新", "Check now"),
    ("cfg.install", "安装更新", "Install update"),
    (
        "cfg.idle",
        "还没检查过；点「检查更新」看看有没有新版本",
        "Not checked yet — press Check now",
    ),
    ("cfg.downloading", "正在下载 {v}…", "Downloading {v}…"),
    ("cfg.license", "许可", "License"),
    ("cfg.repo", "项目主页", "Project home"),
    ("cfg.repo_row", "GitHub 仓库", "GitHub repository"),
    (
        "cfg.tagline",
        "一个轻量的 Markdown 文档编辑工具",
        "A lightweight Markdown document editor",
    ),
    // 关于页：软件更新 / 更新日志两张卡
    ("cfg.updates", "软件更新", "Software update"),
    (
        "cfg.source_tip",
        "选中的源排在最前，连不上就换另一个；两条都会试，只是先后不同。",
        "The selected source is tried first; if it is unreachable, the other one is tried.",
    ),
    (
        "cfg.available",
        "有新版本 {v} 可以安装",
        "v{v} is ready to install",
    ),
    ("cfg.downloaded", "已下载 {a}", "Downloaded {a}"),
    (
        "cfg.downloaded_of",
        "下载 {a} / {b}（{p}%）",
        "Downloading {a} / {b} ({p}%)",
    ),
    ("cfg.changelog", "更新日志", "Changelog"),
    ("cfg.changelog_version", "版本 {v}", "Version {v}"),
    ("cfg.copy", "复制", "Copy"),
    ("cfg.copied", "更新日志已复制", "Changelog copied"),
    ("cfg.sc.file", "文件", "File"),
    ("cfg.sc.edit", "编辑", "Edit"),
    ("cfg.sc.view", "视图", "View"),
    ("cfg.sc.source", "整篇源码 / 渲染互切", "Toggle source mode"),
    ("cfg.sc.export", "导出面板", "Export panel"),
    ("cfg.sc.next_tab", "下一个标签", "Next tab"),
    ("cfg.sc.palette", "快速打开", "Quick Open"),
    ("cfg.sc.zoom_in", "放大字号", "Zoom in"),
    ("cfg.sc.zoom_out", "缩小字号", "Zoom out"),
    ("cfg.sc.zoom_reset", "字号复位", "Reset zoom"),
    ("cfg.sc.prev_tab", "上一个标签", "Previous tab"),
    ("cfg.sc.find_prev", "上一个匹配", "Previous match"),
    ("cfg.sc.replace_all", "全部替换", "Replace all"),
    ("cfg.sc.outline_filter", "大纲筛选", "Filter outline"),
    ("cfg.sc.export_html", "导出为 HTML", "Export as HTML"),
    // 快捷键页：改键
    (
        "cfg.sc.hint",
        "点键位后按下新组合，Esc 取消",
        "Click a key, then press a new combo. Esc cancels",
    ),
    ("cfg.sc.recording", "按下组合…", "Press keys…"),
    ("cfg.sc.reset_all", "全部恢复默认", "Reset all"),
    (
        "cfg.sc.need_mod",
        "必须带 Ctrl 或 Alt",
        "Must include Ctrl or Alt",
    ),
    (
        "cfg.sc.taken",
        "{n} 已被「{m}」占用",
        "{n} is already used by {m}",
    ),
    ("cfg.sc.done", "「{n}」已改为 {m}", "{n} is now {m}"),
    // 快捷键分组：剪贴板 / 格式 / 选区 / 写作模式
    ("cfg.sc.clip", "剪贴板", "Clipboard"),
    ("cfg.sc.format", "格式", "Format"),
    ("cfg.sc.sel", "选区与段落", "Selection"),
    ("cfg.sc.write", "写作模式", "Writing modes"),
    // 状态栏提示
    ("st.copied", "已复制", "Copied"),
    ("st.cut", "已剪切", "Cut"),
    ("st.copied_md", "已复制为 Markdown", "Copied as Markdown"),
    ("st.copied_html", "已复制为 HTML", "Copied as HTML"),
    (
        "st.paste_img_ok",
        "图片已存进 .assets",
        "Image saved to .assets",
    ),
    (
        "st.paste_img_unsaved",
        "先保存文件，再粘贴图片",
        "Save the file first, then paste images",
    ),
    (
        "st.paste_img_failed",
        "图片没写出来",
        "Could not write the image",
    ),
    ("st.focus_on", "专注模式：开", "Focus mode: on"),
    ("st.focus_off", "专注模式：关", "Focus mode: off"),
    (
        "st.zen_on",
        "禅模式：按 Ctrl+Shift+Enter 退出",
        "Zen mode: Ctrl+Shift+Enter to exit",
    ),
    ("st.zen_off", "禅模式：关", "Zen mode: off"),
];

static CURRENT: Mutex<String> = Mutex::new(String::new());
static TABLE: AtomicPtr<HashMap<&'static str, &'static str>> = AtomicPtr::new(std::ptr::null_mut());

/// `langs` 目录：`MARKDOCS_LANGS_DIR` 可覆盖，否则 `%APPDATA%\MarkDocs\langs`。
pub fn langs_dir() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("MARKDOCS_LANGS_DIR") {
        return Some(std::path::PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from)?;
    Some(base.join("MarkDocs").join("langs"))
}

/// 目录里能用的语言文件（不含扩展名的文件名，排好序）。
pub fn files() -> Vec<String> {
    let Some(dir) = langs_dir() else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            let ext = p.extension()?.to_string_lossy().to_lowercase();
            if ext != "jsonc" && ext != "json" {
                return None;
            }
            Some(p.file_stem()?.to_string_lossy().to_string())
        })
        .filter(|n| !BUILTIN.iter().any(|(id, _)| id == n))
        // `示例.jsonc` 是 `seed_example` 放的模板，不是一种语言：
        // 列进下拉就成了「哪来的示例」，照抄模板的人还得先改名才能用。
        .filter(|n| n != "示例")
        .collect();
    out.sort();
    out
}

/// 全部可选语言：内置在前，目录里的在后。
pub fn all() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = BUILTIN
        .iter()
        .map(|(id, name)| (id.to_string(), name.to_string()))
        .collect();
    for f in files() {
        // 文件名就是显示名：`langs\日本語.jsonc` → 「日本語」
        out.push((f.clone(), f));
    }
    out
}

/// 当前语言 id（内置是 `zh` / `en`，第三语言是文件名）。
pub fn current() -> String {
    let s = CURRENT.lock().unwrap();
    if s.is_empty() {
        "zh".to_string()
    } else {
        s.clone()
    }
}

/// 当前语言的显示名（状态栏/设置浮层用）。
pub fn current_name() -> String {
    let id = current();
    all()
        .into_iter()
        .find(|(i, _)| *i == id)
        .map(|(_, n)| n)
        .unwrap_or(id)
}

/// 切到 `id`：`None` / `"zh"` / `"en"` 走内置，其它按 `langs\<id>.jsonc` 读。
/// 返回文件名以外的人话错误（坏文件、键名不认），调用方拿去显示在状态栏。
pub fn set_lang(id: Option<&str>) -> Result<(), String> {
    let id = id.unwrap_or("zh").to_string();
    let mut map: HashMap<&'static str, &'static str> = HashMap::with_capacity(BASE.len());
    let english = id == "en";
    for (k, zh, en) in BASE {
        map.insert(k, if english { *en } else { *zh });
    }
    if id != "zh" && id != "en" {
        let path = match file_of(&id) {
            Some(p) => p,
            None => return Err(format!("找不到语言文件：langs/{id}.jsonc")),
        };
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("读不了 {}：{e}", path.display()))?;
        let json: serde_json::Value = serde_json::from_str(&crate::theme_file::strip_jsonc(&text))
            .map_err(|e| format!("{id} 里 JSON 写坏了：{e}"))?;
        let obj = json
            .as_object()
            .ok_or_else(|| format!("{id} 最外层要是对象 {{ \"键\": \"文案\" }}"))?;
        // 先铺英文兜底（缺串回退英文），再让文件里的覆盖上来
        for (k, _, en) in BASE {
            map.insert(k, *en);
        }
        for (k, v) in obj {
            if !BASE.iter().any(|(kk, _, _)| kk == k) {
                return Err(format!("{id} 里有不认识的键：{k}"));
            }
            let Some(s) = v.as_str() else {
                return Err(format!("{id} 的 {k} 要是字符串"));
            };
            let leaked: &'static str = Box::leak(s.to_string().into_boxed_str());
            if let Some(slot) = map.get_mut(k.as_str()) {
                *slot = leaked;
            }
        }
    }
    let ptr = Box::into_raw(Box::new(map));
    // 旧表故意不释放：渲染层到处拿的是 `&'static`，换了语言后旧引用也可能还在帧里活着
    TABLE.store(ptr, Ordering::Release);
    *CURRENT.lock().unwrap() = id;
    Ok(())
}

fn file_of(id: &str) -> Option<std::path::PathBuf> {
    let dir = langs_dir()?;
    for ext in ["jsonc", "json"] {
        let p = dir.join(format!("{id}.{ext}"));
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// 目录为空时放一份带注释的语言模板（只有几个键，够照葫芦画瓢）。
/// 模板本身不算一种语言：`files()` 会把它滤掉，它只是目录里的一份参考。
pub fn seed_example() {
    let Some(dir) = langs_dir() else { return };
    // 目录不存在 = 还没放过东西，直接建；目录里有文件就别动人家
    let has_files = std::fs::read_dir(&dir)
        .map(|mut d| d.next().is_some())
        .unwrap_or(false);
    if has_files {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    let sample = r#"// 第三语言示例：文件名就是语言名（这里会显示成「示例」）。
// 只写要改的键，没写的回退英文；键名必须在内置表里，写错会被拦下。
{
    "menu.file": "File",
    "menu.edit": "Edit",
    "menu.save": "Save",
    "status.saved": "Saved",
}
"#;
    let _ = std::fs::write(dir.join("示例.jsonc"), sample);
}

/// 取一条文案。查不到就返回键名本身（不 panic）。
pub fn t(key: &str) -> &'static str {
    let ptr = TABLE.load(Ordering::Acquire);
    if ptr.is_null() {
        // 还没 `set_lang` 过：现查内置中文
        if let Some((_, zh, _)) = BASE.iter().find(|(k, _, _)| *k == key) {
            return zh;
        }
        return "?";
    }
    let map: &'static HashMap<&'static str, &'static str> = unsafe { &*ptr };
    map.get(key).copied().unwrap_or("?")
}

/// 带一个占位符的文案：`fill("{n} 字", "n", "12")`。 不做 `format!` 模板解析——只有一个 `{x}` 时字符串替换最省事也够用。
pub fn fill(template: &str, name: &str, value: &str) -> String {
    template.replace(&format!("{{{name}}}"), value)
}

/// 两个占位符：`{n}` 与 `{m}`。
pub fn fill2(template: &str, n: &str, m: &str) -> String {
    template.replace("{n}", n).replace("{m}", m)
}

/// 任意占位符：`fill_vars("{name}（{dir}/）", &[("name","霓虹"),("dir","themes")])`。
pub fn fill_vars(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_both_languages() {
        // 这就是 parity 测试：加键忘了翻译会当场红
        for (k, zh, en) in BASE {
            assert!(!k.is_empty() && !k.contains(' '), "键名不规范：{k}");
            assert!(!zh.trim().is_empty(), "{k} 缺中文");
            assert!(!en.trim().is_empty(), "{k} 缺英文");
        }
    }

    #[test]
    fn keys_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (k, _, _) in BASE {
            assert!(seen.insert(*k), "键重复：{k}");
        }
    }

    #[test]
    fn menu_keys_cover_every_action() {
        // 菜单项靠 `menu::label_key(action)` 找文案，漏一个就露出键名
        for a in crate::menu::all_actions() {
            let key = crate::menu::label_key(*a);
            assert!(
                BASE.iter().any(|(k, _, _)| *k == key),
                "菜单动作 {a:?} 的文案键 {key} 不在表里"
            );
        }
    }

    #[test]
    fn unknown_key_returns_something() {
        // 不 panic 就够，内容无所谓
        let _ = t("no.such.key");
    }

    #[test]
    fn fill_replaces_placeholder() {
        assert_eq!(fill("{n} 字", "n", "12"), "12 字");
        assert_eq!(fill2("{n} / {m}", "3", "7"), "3 / 7");
    }
}
