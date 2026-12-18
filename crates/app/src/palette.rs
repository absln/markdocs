//! Ctrl+P 快速打开：整个项目目录的 Markdown 索引 + 模糊筛选。
//!
//! 数据在 `markdocs-core::index`（倒排 + 打分 + 片段），这一层只管
//! 「什么时候扫、扫到哪些文件、面板开着时键盘给谁」。渲染在 `main.rs`，
//! 因为需要 MarkDocs 的点击回调。这样本文件不依赖 `MarkDocs`，可独立测。

use std::path::{Path, PathBuf};

use markdocs_core::index::{parse_entry, FileEntry, Hit, RenamePlan, WorkspaceIndex};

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

    /// 从磁盘重建索引（同步扫描，调用点应保证目录不会太大）
    pub fn rebuild(&mut self, root: &Path) {
        let mut files: Vec<FileEntry> = Vec::new();
        let mut budget = MAX_ENTRIES;
        walk(root, 0, &mut files, &mut budget);
        self.stems.clear();
        for f in &files {
            if let Some(stem) = f.path.file_stem() {
                *self
                    .stems
                    .entry(stem.to_string_lossy().to_lowercase())
                    .or_insert(0) += 1;
            }
        }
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

/// 递归收 `.md` / `.markdown`，跳过隐藏目录、target、node_modules。
fn walk(dir: &Path, depth: usize, out: &mut Vec<FileEntry>, budget: &mut usize) {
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
            walk(&p, depth + 1, out, budget);
        } else {
            let lower = name.to_lowercase();
            if !(lower.ends_with(".md") || lower.ends_with(".markdown")) {
                continue;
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
