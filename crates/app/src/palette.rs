//! Ctrl+P 快速打开：整个项目目录的 Markdown 索引 + 模糊筛选。
//!
//! 数据在 `markdocs-core::index`（倒排 + 打分 + 片段），这一层只管
//! 「什么时候扫、扫到哪些文件、面板开着时键盘给谁」。渲染在 `main.rs`，
//! 因为需要 MarkDocs 的点击回调。这样本文件不依赖 `MarkDocs`，可独立测。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use markdocs_core::index::{
    FileEntry, Hit, RenamePlan, WorkspaceIndex, decode_cache, encode_cache, fnv1a, parse_entry,
};

/// 面板一屏显示几行
pub const PALETTE_ROWS: usize = 9;
/// 单次扫描最多收多少个文件（防止在超大仓库里把首屏卡住）
const MAX_FILES: usize = 3000;
/// 单次扫描最多看多少个目录项
const MAX_ENTRIES: usize = 20000;
/// 递归深度上限
const MAX_DEPTH: usize = 8;

/// 双链在一个项目里的四种处境（渲染要用，所以每帧都会问，必须是 O(1) 查表）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WikiState {
    /// 还没建过索引：不判对错，按普通双链上色
    Unknown,
    /// 命中且唯一
    Ok,
    /// 项目里没有这个文件
    Missing,
    /// 有多个同名文件，指不明
    Ambiguous,
}

/// 快速打开面板状态（挂在 `MarkDocs` 上的一个字段）
#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub query: String,
    pub hits: Vec<Hit>,
    pub cur: usize,
    index: Option<WorkspaceIndex>,
    /// 当前索引覆盖的项目根；文档换项目时用它判断要不要重建
    root: Option<PathBuf>,
    /// 小写文件名（不含 .md）→ 出现次数：双链的着色要每帧查，不能走线性扫描
    stems: std::collections::HashMap<String, usize>,
    /// 反链面板：谁引用了当前这篇
    pub backlinks_open: bool,
    pub backlinks: Vec<(PathBuf, usize, String)>,
    pub backlink_cur: usize,
    /// 未链接的提及（正文提到名字但没写成 `[[双链]]`）
    pub mentions: Vec<(PathBuf, usize, String)>,
    /// 上次扫描复用了多少条缓存（诊断用：全复用说明一次盘都没读）
    pub reused: usize,
    /// 缓存目录覆盖（默认 `%APPDATA%\MarkDocs\index`；测试用）
    cache_dir: Option<PathBuf>,
}

impl Palette {
    /// 打开/关闭文档后调用：项目根变了才重建索引（同一项目内切文件不重复扫盘）
    pub fn sync_doc(&mut self, doc: &Path) {
        let root = markdocs_core::project::project_root_for(doc)
            .or_else(|| doc.parent().map(|d| d.to_path_buf()));
        let Some(root) = root else { return };
        if self.root.as_deref() == Some(root.as_path()) {
            return;
        }
        self.rebuild(&root);
    }

    /// 从磁盘重建索引。第一次扫全量、之后按 mtime/size 增量（复用上次的解析结果）。
    ///
    /// 同步扫描（调用点应保证目录不会太大），但**已解析过的文件不再重读**：
    /// 缓存存在 `%APPDATA%\MarkDocs\index\<项目根哈希>.txt`，改过的文件才重新解析。
    pub fn rebuild(&mut self, root: &Path) {
        let raw = self
            .cache_path(root)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        // 缓存坏了/版本不符就是空表：整份重扫，不半信半疑地用
        let prev: HashMap<PathBuf, FileEntry> = decode_cache(&raw)
            .map(|files| files.into_iter().map(|f| (f.path.clone(), f)).collect())
            .unwrap_or_default();

        let mut files: Vec<FileEntry> = Vec::new();
        let mut budget = MAX_ENTRIES;
        let mut reused = 0usize;
        walk(root, 0, &mut files, &mut budget, &prev, &mut reused);
        self.stems.clear();
        for f in &files {
            if let Some(stem) = f.path.file_stem() {
                *self
                    .stems
                    .entry(stem.to_string_lossy().to_lowercase())
                    .or_insert(0) += 1;
            }
        }
        // 内容没变化就不写盘（节流：切来切去不制造磁盘噪音）
        let body = encode_cache(&files);
        if body != raw {
            if let Some(p) = self.cache_path(root) {
                save_cache(p, body);
            }
        }
        self.reused = reused;
        self.index = Some(WorkspaceIndex::build(files));
        self.root = Some(root.to_path_buf());
        if self.open {
            self.refilter();
        }
    }

    /// 索引建过没有（双链着色需要它判断「指得到吗」）
    pub fn ready(&self) -> bool {
        self.index.is_some()
    }

    /// 重算反链：谁在用 `[[当前文件名]]` 指我。
    ///
    /// `doc` 是当前文档；没保存过的文档没有名字，反链自然为空。
    pub fn load_backlinks(&mut self, doc: &Path) {
        self.backlinks.clear();
        self.backlink_cur = 0;
        let Some(idx) = self.index.as_ref() else {
            return;
        };
        let Some(stem) = doc.file_stem().map(|s| s.to_string_lossy().to_string()) else {
            return;
        };
        let skip = idx
            .index_of(doc)
            .or_else(|| idx.index_of(&std::path::PathBuf::from(doc)));
        for b in idx.backlinks(&stem, skip) {
            let Some(f) = idx.files.get(b.file) else {
                continue;
            };
            self.backlinks.push((f.path.clone(), b.line, b.text));
        }
    }

    /// 未链接的提及：提到了本文名字却没写成双链的那些行
    pub fn load_mentions(&mut self, doc: &Path) {
        self.mentions.clear();
        let Some(idx) = self.index.as_ref() else {
            return;
        };
        let Some(stem) = doc.file_stem().map(|s| s.to_string_lossy().to_string()) else {
            return;
        };
        let skip = idx.index_of(doc);
        for b in idx.unlinked_mentions(&stem, skip) {
            let Some(f) = idx.files.get(b.file) else {
                continue;
            };
            self.mentions.push((f.path.clone(), b.line, b.text));
        }
    }

    /// 反链面板一行：(文件名, `第 N 行`, 片段, 是否选中)
    pub fn backlink_rows(&self) -> Vec<(String, String, String, bool)> {
        self.backlinks
            .iter()
            .enumerate()
            .map(|(i, (p, line, text))| {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                (
                    name,
                    format!("第 {} 行", line + 1),
                    text.clone(),
                    i == self.backlink_cur,
                )
            })
            .collect()
    }

    pub fn backlink_path_at(&self, i: usize) -> Option<PathBuf> {
        self.backlinks.get(i).map(|(p, _, _)| p.clone())
    }

    pub fn backlink_next(&mut self) {
        if !self.backlinks.is_empty() {
            self.backlink_cur = (self.backlink_cur + 1) % self.backlinks.len();
        }
    }

    pub fn backlink_prev(&mut self) {
        if !self.backlinks.is_empty() {
            self.backlink_cur =
                (self.backlink_cur + self.backlinks.len() - 1) % self.backlinks.len();
        }
    }

    /// 双链指得到指不到（O(1)，渲染每帧调用）
    pub fn wiki_state(&self, name: &str) -> WikiState {
        if self.index.is_none() {
            return WikiState::Unknown;
        }
        let key = name.trim().trim_end_matches(".md").to_lowercase();
        match self.stems.get(&key) {
            None | Some(0) => WikiState::Missing,
            Some(1) => WikiState::Ok,
            Some(_) => WikiState::Ambiguous,
        }
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.close();
            return;
        }
        self.open = true;
        self.query.clear();
        self.refilter();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.hits.clear();
        self.cur = 0;
    }

    pub fn push(&mut self, s: &str) {
        self.query.push_str(s);
        self.refilter();
    }

    pub fn pop(&mut self) {
        self.query.pop();
        self.refilter();
    }

    pub fn next(&mut self) {
        if !self.hits.is_empty() {
            self.cur = (self.cur + 1) % self.hits.len();
        }
    }

    pub fn prev(&mut self) {
        if !self.hits.is_empty() {
            self.cur = (self.cur + self.hits.len() - 1) % self.hits.len();
        }
    }

    /// 当前选中项对应的文件路径
    /// 解析 `[[名字]]` 指向哪个文件：`Ok(路径)` 唯一命中，`Err(msg)` 给出人话原因
    /// （还没索引 / 找不到 / 重名几处）。
    pub fn wiki_target(&mut self, name: &str) -> Result<PathBuf, String> {
        let idx = match &self.index {
            Some(i) => i,
            None => return Err("还没有建索引（Ctrl+P 扫一次即可）".to_string()),
        };
        match idx.resolve_wiki(name) {
            Ok(i) => idx
                .files
                .get(i)
                .map(|f| f.path.clone())
                .ok_or_else(|| "索引里没有这条记录".to_string()),
            Err(0) => Err(format!("项目里找不到「{name}」")),
            Err(n) => Err(format!("「{name}」有 {n} 个同名文件，无法确定跳哪个")),
        }
    }

    /// 改名计划：把全库指向 `old_stem` 的引用改成 `new_stem`（`load` 负责读原文 + 哈希）
    pub fn plan_rename(
        &self,
        old_stem: &str,
        new_stem: &str,
        skip: Option<&Path>,
        load: impl Fn(&Path) -> Option<(String, u64)>,
    ) -> Result<RenamePlan, String> {
        match &self.index {
            Some(i) => i.rename_plan(old_stem, new_stem, skip, load),
            None => Ok(RenamePlan::default()),
        }
    }

    pub fn cur_path(&self) -> Option<PathBuf> {
        let idx = self.index.as_ref()?;
        let hit = self.hits.get(self.cur)?;
        idx.files.get(hit.file).map(|f| f.path.clone())
    }

    /// 第 i 个命中项的文件路径（渲染时给每一行点自己那一条用）
    pub fn path_at(&self, i: usize) -> Option<PathBuf> {
        let idx = self.index.as_ref()?;
        let f = idx.files.get(self.hits.get(i)?.file)?;
        Some(f.path.clone())
    }

    /// 第 i 个命中项：(文件名, 相对目录, 片段, 是否选中)
    pub fn rows(&self) -> Vec<(String, String, String, bool)> {
        let Some(idx) = self.index.as_ref() else {
            return Vec::new();
        };
        let root = self.root.clone().unwrap_or_default();
        self.hits
            .iter()
            .take(PALETTE_ROWS)
            .enumerate()
            .filter_map(|(i, h)| {
                let f = idx.files.get(h.file)?;
                let name = f
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let dir = f
                    .path
                    .parent()
                    .map(|d| d.strip_prefix(&root).unwrap_or(d).display().to_string())
                    .unwrap_or_default();
                Some((name, dir, h.snippet.clone(), i == self.cur))
            })
            .collect()
    }

    /// 状态栏提示文字
    pub fn status(&self) -> String {
        let total = self.index.as_ref().map(|i| i.len()).unwrap_or(0);
        if self.open {
            format!(
                "快速打开：{}　({}/{} 项，Enter 打开 · ↑↓ 选 · Esc 取消)",
                if self.query.is_empty() {
                    "输入文件名或标题"
                } else {
                    self.query.as_str()
                },
                self.hits.len().min(PALETTE_ROWS).min(self.hits.len()),
                total
            )
        } else {
            String::new()
        }
    }

    fn refilter(&mut self) {
        let Some(idx) = self.index.as_ref() else {
            self.hits.clear();
            self.cur = 0;
            return;
        };
        // 空查询：按路径自然序列出前若干篇，方便"随手翻一个"
        self.hits = if self.query.trim().is_empty() {
            idx.files
                .iter()
                .take(PALETTE_ROWS)
                .enumerate()
                .map(|(i, f)| Hit {
                    file: i,
                    score: 0,
                    snippet: f.title.clone(),
                    line: 0,
                })
                .collect()
        } else {
            idx.search(&self.query)
        };
        self.cur = 0;
    }
}

/// 缓存目录：`%APPDATA%\MarkDocs\index`（`MARKDOCS_INDEX_DIR` 可覆盖，测试用）
fn cache_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MARKDOCS_INDEX_DIR") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))?;
    Some(base.join("MarkDocs").join("index"))
}

impl Palette {
    /// 测试用：把索引缓存指到别处，免得污染真实的那份
    #[cfg(test)]
    fn with_cache_dir(mut self, dir: PathBuf) -> Self {
        self.cache_dir = Some(dir);
        self
    }

    /// 一个项目根对应一个缓存文件：路径小写后取 FNV-1a 当文件名
    /// （项目根可能含中文、空格、反斜杠，直接拼进文件名会出事）。
    fn cache_path(&self, root: &Path) -> Option<PathBuf> {
        let dir = self.cache_dir.clone().or_else(cache_dir)?;
        let key = fnv1a(root.to_string_lossy().to_lowercase().as_bytes());
        Some(dir.join(format!("{key:016x}.txt")))
    }
}

/// 每个缓存文件最后一次排队的扫描代次：只有最新那次真的写盘，
/// 免得连续切项目时一串后台线程互相覆盖。
fn write_gens() -> &'static Mutex<HashMap<PathBuf, u64>> {
    static GENS: OnceLock<Mutex<HashMap<PathBuf, u64>>> = OnceLock::new();
    GENS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 落盘走后台线程 + 300ms 节流：开项目是热路径，不在这里等磁盘。
fn save_cache(path: PathBuf, body: String) {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let my_gen = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    write_gens().lock().unwrap().insert(path.clone(), my_gen);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        // 期间又扫过一次就别写了，让最新的那次去写
        if write_gens().lock().unwrap().get(&path).copied() != Some(my_gen) {
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, body);
    });
}

/// 递归收 `.md` / `.markdown`，跳过隐藏目录、target、node_modules。
///
/// `prev` 是上次缓存里的条目：mtime 与 size 都对得上就直接复用那份解析结果，
/// 不读盘、不重新解析——这是「重复打开项目不重建」的全部秘密。
fn walk(
    dir: &Path,
    depth: usize,
    out: &mut Vec<FileEntry>,
    budget: &mut usize,
    prev: &HashMap<PathBuf, FileEntry>,
    reused: &mut usize,
) {
    if depth > MAX_DEPTH || *budget == 0 || out.len() >= MAX_FILES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    // 排一下序，保证两次扫描顺序一致（面板列表不会跳）
    let mut items: Vec<PathBuf> = Vec::new();
    for e in rd.flatten() {
        *budget = budget.saturating_sub(1);
        if *budget == 0 {
            break;
        }
        items.push(e.path());
    }
    items.sort();
    for p in items {
        if out.len() >= MAX_FILES {
            return;
        }
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if p.is_dir() {
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            walk(&p, depth + 1, out, budget, prev, reused);
        } else {
            let lower = name.to_lowercase();
            if !(lower.ends_with(".md") || lower.ends_with(".markdown")) {
                continue;
            }
            // 新鲜度：mtime + size。两者都没变就当内容也没变（mtime 同秒改两次
            // 通常 size 已经变了；真撞上就下次增量时重解析，最差慢一帧）
            if let Some(old) = prev.get(&p)
                && let Ok(meta) = std::fs::metadata(&p)
            {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64);
                if old.mtime == mtime && old.size == Some(meta.len()) {
                    *reused += 1;
                    out.push(old.clone());
                    continue;
                }
            }
            let Ok(src) = std::fs::read_to_string(&p) else {
                continue;
            };
            out.push(parse_entry(&p, &src));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("markdocs-palette-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn rebuild_and_filter() {
        let d = tmpdir("filter");
        std::fs::write(d.join("alpha.md"), "# 甲\n\n正文关于网络\n").unwrap();
        std::fs::write(d.join("beta.md"), "# 乙\n\n另一个主题\n").unwrap();
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub/gamma.md"), "# 丙\n\n网络请求\n").unwrap();
        std::fs::write(d.join("note.txt"), "不该被索引").unwrap();

        let mut p = Palette::default();
        p.rebuild(&d);
        assert_eq!(p.index.as_ref().unwrap().len(), 3, "只收 md");
        p.toggle();
        assert!(p.open);
        assert_eq!(p.hits.len(), 3, "空查询列出全部");
        p.push("网络");
        assert_eq!(p.hits.len(), 2, "两篇提到网络");
        while !p.query.is_empty() {
            p.pop();
        }
        p.push("甲");
        assert_eq!(p.hits.len(), 1);
        assert!(p.cur_path().unwrap().ends_with("alpha.md"));
        p.next();
        p.prev();
        assert_eq!(p.cur, 0);
        p.close();
        assert!(!p.open && p.query.is_empty() && p.hits.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 索引缓存：第二次扫同一项目不复用读盘、改过的文件会被重新解析、
    /// 缓存文件真落在指定目录里。
    #[test]
    fn rebuild_reuses_cache_and_picks_up_changes() {
        let d = tmpdir("incremental");
        let cache = tmpdir("incremental-cache");
        std::fs::write(d.join("a.md"), "# 甲\n\n第一版正文\n").unwrap();
        std::fs::write(d.join("b.md"), "# 乙\n\n另一篇\n").unwrap();

        let mut p = Palette::default().with_cache_dir(cache.clone());
        p.rebuild(&d);
        assert_eq!(p.index.as_ref().unwrap().len(), 2);
        assert_eq!(p.reused, 0, "第一次没有任何缓存可用");

        // 等后台线程把缓存写下来（节流 300ms）
        std::thread::sleep(std::time::Duration::from_millis(700));
        let files: Vec<PathBuf> = std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(files.len(), 1, "一个项目根一个缓存文件：{files:?}");

        // 第二次：两个文件都该复用缓存
        p.rebuild(&d);
        assert_eq!(p.reused, 2, "mtime/size 没变就该直接复用");

        // 改一篇：只有它被重新解析，新内容立刻能搜到
        std::fs::write(d.join("a.md"), "# 甲\n\n第二版里出现了新词\n").unwrap();
        p.rebuild(&d);
        assert_eq!(p.reused, 1, "只有没改的那篇复用");
        p.toggle();
        p.push("新词");
        assert_eq!(p.hits.len(), 1, "改过的内容要进索引");
        assert!(p.cur_path().unwrap().ends_with("a.md"));

        // 删文件：条目跟着消失
        p.close();
        std::fs::remove_file(d.join("b.md")).unwrap();
        p.rebuild(&d);
        assert_eq!(p.index.as_ref().unwrap().len(), 1, "删掉的不该留在索引里");

        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn wiki_state_tells_missing_ok_and_ambiguous() {
        let d = tmpdir("wiki");
        std::fs::write(d.join("01-旧桥.md"), "# 旧桥\n").unwrap();
        std::fs::create_dir_all(d.join("a")).unwrap();
        std::fs::create_dir_all(d.join("b")).unwrap();
        // 同名文件放两处：双链指不明，必须报歧义而不是随便挑一个
        std::fs::write(d.join("a/重复.md"), "# 甲\n").unwrap();
        std::fs::write(d.join("b/重复.md"), "# 乙\n").unwrap();

        let mut p = Palette::default();
        assert_eq!(
            p.wiki_state("01-旧桥"),
            WikiState::Unknown,
            "没索引时不判对错"
        );

        p.rebuild(&d);
        assert_eq!(p.wiki_state("01-旧桥"), WikiState::Ok);
        assert_eq!(p.wiki_state("01-旧桥.md"), WikiState::Ok, "带后缀也认");
        assert_eq!(p.wiki_state("重复"), WikiState::Ambiguous);
        assert_eq!(p.wiki_state("不存在的笔记"), WikiState::Missing);

        // 点进去：唯一命中给路径，歧义/缺失给原因
        assert!(p.wiki_target("01-旧桥").unwrap().ends_with("01-旧桥.md"));
        assert!(p.wiki_target("不存在的笔记").is_err());
        assert!(p.wiki_target("重复").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn backlinks_rows_carry_file_line_and_snippet() {
        let d = tmpdir("backlinks");
        std::fs::write(d.join("01-旧桥.md"), "# 旧桥\n\n正文\n").unwrap();
        std::fs::write(
            d.join("02-索引.md"),
            "# 索引\n\n见 [[01-旧桥]] 与 [[01-旧桥|那座桥]]\n",
        )
        .unwrap();
        std::fs::write(d.join("03-无关.md"), "# 无关\n").unwrap();

        let mut p = Palette::default();
        p.rebuild(&d);
        p.load_backlinks(&d.join("01-旧桥.md"));

        let rows = p.backlink_rows();
        assert_eq!(rows.len(), 1, "同一行里的多处双链只算一条上下文");
        assert_eq!(rows[0].0, "02-索引.md");
        assert!(rows[0].1.starts_with("第"), "要带行号：{}", rows[0].1);
        assert!(rows[0].2.contains("01-旧桥"), "片段带原文：{}", rows[0].2);
        assert!(rows[0].3, "第一行默认选中");
        assert!(p.backlink_path_at(0).unwrap().ends_with("02-索引.md"));

        // 只有一条时上下键不能把它选丢
        p.backlink_next();
        assert_eq!(p.backlink_cur, 0);
        p.backlink_prev();
        assert_eq!(p.backlink_cur, 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sync_doc_keeps_index_when_same_root() {
        let d = tmpdir("sync");
        std::fs::write(d.join("one.md"), "# 一\n").unwrap();
        let mut p = Palette::default();
        p.sync_doc(&d.join("one.md"));
        assert_eq!(p.index.as_ref().unwrap().len(), 1);
        // 同目录再开一个文件不重建
        std::fs::write(d.join("two.md"), "# 二\n").unwrap();
        p.sync_doc(&d.join("two.md"));
        assert_eq!(p.index.as_ref().unwrap().len(), 1, "同根不重建");
        // 换目录才重扫
        let e = tmpdir("sync2");
        std::fs::write(e.join("x.md"), "# X\n").unwrap();
        p.sync_doc(&e.join("x.md"));
        assert_eq!(p.index.as_ref().unwrap().len(), 1);
        assert!(p.root.as_ref().unwrap().to_string_lossy().contains("sync2"));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&e);
    }
}
