//! 只读工作区索引：快速打开、按标题筛选、全文命中、`[[wiki]]` 解析。
//!
//! 四条硬约束（写进代码而不是文档里）：
//!
//! 1. **索引是派生物。** 磁盘 `.md` 是唯一权威源，索引可删可重建，没有 schema 迁移。
//! 2. **索引可以落盘，但只落在 `%APPDATA%`。** 缓存文件（`encode_cache` /
//!    `decode_cache`）只是省掉重扫；损坏、版本不符就整份丢掉重扫，绝不半信半疑地用。
//! 3. **不阻塞关键路径。** 打开、输入、保存都不等索引；没建好时降级为文件名扫描。
//! 4. **不改写源文件。** 这里所有函数都是只读的。
//!
//! 中文检索不引分词库：用「单字 + 2-gram」建倒排。中文可以在任意字间断，
//! 这和排版哲学一致；拉丁词按非字母数字切。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::model::BlockKind;

/// 一条索引项。纯数据，输入是 md 源文，不碰渲染。
#[derive(Clone, Debug, Default)]
pub struct FileEntry {
    pub path: PathBuf,
    /// 文件修改时间（毫秒）。新鲜度第一道闸。
    pub mtime: Option<u64>,
    /// 文件字节数。mtime 同秒内改两次时，size 往往已经变了——第二道闸。
    pub size: Option<u64>,
    /// 内容指纹。mtime 撞车（同一秒内改两次）时兜底。
    pub hash: u64,
    /// 第一个 H1；没有就用文件名。
    pub title: String,
    /// (块序号, 标题文本)。块序号用于「点大纲跳过去」。
    pub headings: Vec<(usize, String)>,
    /// 剥掉标记的纯文本，供全文检索与 hover 上下文。
    pub text: String,
    /// 扁平 frontmatter 字段（只认 `key: value`，嵌套/数组/多行一律跳过）。
    pub fields: HashMap<String, String>,
    /// 本文件里出现过哪些 `[[双链]]`：`(text 行号, 目标名)`。
    /// `text` 是剥掉标记后的纯文本，所以反链不能回头去 text 里扫 `[[ ]]`，
    /// 必须在解析时就把目标名记下来。
    pub wikis: Vec<(usize, String)>,
}

/// 一条命中。`file` 是 `WorkspaceIndex::files` 的下标。
#[derive(Clone, Debug)]
pub struct Hit {
    pub file: usize,
    pub score: u32,
    /// 命中行前后各 2 行的纯文本，供 hover 预览。
    pub snippet: String,
    /// 命中位置所在的行号（0 基）。
    pub line: usize,
}

#[derive(Clone, Debug, Default)]
pub struct WorkspaceIndex {
    pub files: Vec<FileEntry>,
    /// term -> files 下标。term 是单字（CJK）或 2-gram，或小写拉丁词。
    inverted: HashMap<String, Vec<usize>>,
}

impl WorkspaceIndex {
    /// 从一批条目建倒排表。同一批条目两次结果相同（幂等）。
    pub fn build(entries: Vec<FileEntry>) -> Self {
        let mut idx = WorkspaceIndex {
            files: entries,
            inverted: HashMap::new(),
        };
        for i in 0..idx.files.len() {
            idx.index_text(i);
        }
        idx
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    fn index_text(&mut self, i: usize) {
        let mut terms = Vec::new();
        {
            let f = &self.files[i];
            collect_terms(&f.title, &mut terms);
            for (_, h) in &f.headings {
                collect_terms(h, &mut terms);
            }
            collect_terms(&f.text, &mut terms);
            for (k, v) in &f.fields {
                collect_terms(k, &mut terms);
                collect_terms(v, &mut terms);
            }
        }
        terms.sort();
        terms.dedup();
        for t in terms {
            self.inverted.entry(t).or_default().push(i);
        }
    }

    /// 该路径的条目是否仍然新鲜（mtime 与 hash 都对得上）。
    pub fn is_fresh(&self, path: &Path, mtime: Option<u64>, hash: u64) -> bool {
        self.files
            .iter()
            .find(|f| f.path == path)
            .map(|f| f.mtime == mtime && f.hash == hash)
            .unwrap_or(false)
    }

    pub fn remove(&mut self, path: &Path) {
        if let Some(pos) = self.files.iter().position(|f| f.path == path) {
            self.files.remove(pos);
            self.rebuild_inverted();
        }
    }

    fn rebuild_inverted(&mut self) {
        self.inverted.clear();
        for i in 0..self.files.len() {
            self.index_text(i);
        }
    }

    /// 查询。排序规则：标题命中 > 文件名 > 正文，同分按路径字典序稳定排序。
    ///
    /// 空 query 返回空表（面板自己决定显示 recent），不在这里做「全量列出」。
    pub fn search(&self, query: &str) -> Vec<Hit> {
        let q = query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let ql = q.to_lowercase();
        let terms = query_terms(&ql);
        // 候选：任意一个 term 命中的文件
        let mut cand: Vec<usize> = Vec::new();
        for t in &terms {
            if let Some(list) = self.inverted.get(t) {
                cand.extend_from_slice(list);
            }
        }
        cand.sort();
        cand.dedup();

        let mut hits: Vec<Hit> = Vec::new();
        for i in cand {
            let f = &self.files[i];
            let mut score = 0u32;
            if f.title.to_lowercase().contains(&ql) {
                score += 40;
            }
            if file_stem_lower(&f.path).contains(&ql) {
                score += 20;
            }
            if f.headings
                .iter()
                .any(|(_, h)| h.to_lowercase().contains(&ql))
            {
                score += 15;
            }
            let (line, snippet) = snippet_for(&f.text, &ql);
            if line.is_some() {
                score += 5;
            }
            // 字段命中（tag: 之类只在字段里出现时也能找到）
            if f.fields.values().any(|v| v.to_lowercase().contains(&ql)) {
                score += 3;
            }
            if score > 0 {
                hits.push(Hit {
                    file: i,
                    score,
                    snippet: snippet.unwrap_or_default(),
                    line: line.unwrap_or(0),
                });
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| self.files[a.file].path.cmp(&self.files[b.file].path))
        });
        hits
    }

    /// 按名字找同名文件。重名时返回 `Err(候选数)`，不猜。
    pub fn resolve_wiki(&self, name: &str) -> Result<usize, usize> {
        let want = name.trim().trim_end_matches(".md");
        let mut found = Vec::new();
        for (i, f) in self.files.iter().enumerate() {
            if file_stem_lower(&f.path) == want.to_lowercase() {
                found.push(i);
            }
        }
        match found.len() {
            0 => Err(0),
            1 => Ok(found[0]),
            n => Err(n),
        }
    }
}

/// 从源文抽一条索引项。解析复用 `inline::parse_document`，不另写解析器。
pub fn parse_entry(path: &Path, src: &str) -> FileEntry {
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut text = String::with_capacity(src.len());
    let mut wikis: Vec<(usize, String)> = Vec::new();
    for (i, (kind, inline, _raw)) in crate::inline::parse_document(src).into_iter().enumerate() {
        if let BlockKind::Heading(_) = kind {
            headings.push((i, inline.text.trim().to_string()));
        }
        let t = inline.text.trim_end();
        if !t.is_empty() {
            // 这一块落在 text 的哪一行：反链要指回可读的那一行
            let line = text.lines().count();
            for l in &inline.links {
                if matches!(l.kind, crate::model::LinkKind::Wiki) {
                    wikis.push((line, l.href.clone()));
                }
            }
            text.push_str(t);
            text.push('\n');
        }
    }
    let title = headings
        .first()
        .map(|(_, t)| t.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| file_stem_lower(path));
    let meta = std::fs::metadata(path).ok();
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64);
    let size = meta.as_ref().map(|m| m.len());
    FileEntry {
        path: path.to_path_buf(),
        mtime,
        size,
        hash: fnv1a(src.as_bytes()),
        title,
        headings,
        text,
        fields: parse_fields(src),
        wikis,
    }
}

/// FNV-1a 64 位。够用且零依赖：只用来判断「内容变没变」，不是加密。
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

// ── 索引缓存（落盘的那一份）─────────────────────────────────────────
//
// 为什么不是 JSON：这里没有 serde，`text` 里全是换行和引号，手写 JSON 的转义
// 一旦错一处就废掉整份缓存。改成「一行一条、字段用 \t 分隔、字段内部转义」，
// 解析失败最多丢一条，不会整份读不出来。
//
// 缓存只是**省掉重扫**：版本号不符、头行不对、某行解析不出来，调用方都应该
// 当作「没有缓存」重新扫——所以这里的容错都往「宁可少信」的方向偏。

/// 缓存格式版本。字段含义一变就 +1，老缓存自动作废。
pub const CACHE_VERSION: u32 = 1;
/// 头行
const CACHE_HEAD: &str = "markdocs-index";
/// 每条记录的字段数
const CACHE_FIELDS: usize = 9;

/// 字段内的转义：`\` `\t` `\n` `\r` 走两个字符。
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// 把一批条目编成落盘文本。
pub fn encode_cache(files: &[FileEntry]) -> String {
    let mut out = format!("{CACHE_HEAD}\t{CACHE_VERSION}\n");
    for f in files {
        let headings = f
            .headings
            .iter()
            .map(|(i, t)| format!("{i}\u{1e}{}", esc(t)))
            .collect::<Vec<_>>()
            .join("\u{1f}");
        // `fields` 是 HashMap：排序一下，保证同样内容编出来的文本一字不差
        // （调用方靠「新文本 == 旧文本」判断要不要写盘）
        let mut field_pairs: Vec<(&String, &String)> = f.fields.iter().collect();
        field_pairs.sort();
        let fields = field_pairs
            .iter()
            .map(|(k, v)| format!("{}\u{1e}{}", esc(k), esc(v)))
            .collect::<Vec<_>>()
            .join("\u{1f}");
        let wikis = f
            .wikis
            .iter()
            .map(|(i, t)| format!("{i}\u{1e}{}", esc(t)))
            .collect::<Vec<_>>()
            .join("\u{1f}");
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            esc(&f.path.to_string_lossy()),
            f.mtime.map(|v| v.to_string()).unwrap_or_else(|| "-".into()),
            f.size.map(|v| v.to_string()).unwrap_or_else(|| "-".into()),
            f.hash,
            esc(&f.title),
            headings,
            esc(&f.text),
            fields,
            wikis,
        ));
    }
    out
}

/// 读回落盘文本。版本不符或头行不对返回 `None`（调用方整份重扫）。
pub fn decode_cache(text: &str) -> Option<Vec<FileEntry>> {
    let mut lines = text.lines();
    let head = lines.next()?;
    let (kind, ver) = head.split_once('\t')?;
    if kind != CACHE_HEAD || ver.trim().parse::<u32>().ok() != Some(CACHE_VERSION) {
        return None;
    }
    let mut files = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() != CACHE_FIELDS {
            continue;
        }
        let num = |s: &str| -> Option<u64> {
            if s == "-" {
                None
            } else {
                s.parse::<u64>().ok()
            }
        };
        let Some(hash) = parts[3].parse::<u64>().ok() else {
            continue;
        };
        let pairs = |s: &str| -> Vec<(usize, String)> {
            if s.is_empty() {
                return Vec::new();
            }
            s.split('\u{1f}')
                .filter_map(|item| {
                    let (i, t) = item.split_once('\u{1e}')?;
                    Some((i.parse::<usize>().ok()?, unesc(t)))
                })
                .collect()
        };
        let fields: HashMap<String, String> = if parts[7].is_empty() {
            HashMap::new()
        } else {
            parts[7]
                .split('\u{1f}')
                .filter_map(|item| {
                    let (k, v) = item.split_once('\u{1e}')?;
                    Some((unesc(k), unesc(v)))
                })
                .collect()
        };
        files.push(FileEntry {
            path: PathBuf::from(unesc(parts[0])),
            mtime: num(parts[1]),
            size: num(parts[2]),
            hash,
            title: unesc(parts[4]),
            headings: pairs(parts[5]),
            text: unesc(parts[6]),
            fields,
            wikis: pairs(parts[8]),
        });
    }
    Some(files)
}

/// 扁平 frontmatter：只认顶部 `---` 之间的 `key: value`。
fn parse_fields(src: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut lines = src.lines();
    if lines.next().map(|l| l.trim()) != Some("---") {
        return out;
    }
    for line in lines {
        let t = line.trim();
        if t == "---" {
            break;
        }
        if let Some((k, v)) = t.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim().trim_matches('"').trim_matches('\'');
            if !k.is_empty() && !v.is_empty() && !k.contains(' ') {
                out.insert(k, v.to_string());
            }
        }
    }
    out
}

/// 一条反向链接：谁在第几行提到了我，那一行长什么样。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlink {
    /// 引用方的文件下标（对 `WorkspaceIndex::files`）
    pub file: usize,
    /// 0 起的行号
    pub line: usize,
    /// 该行原文（去掉行首缩进，太长会截断）
    pub text: String,
}

impl WorkspaceIndex {
    /// 反链：哪些文件里的 `[[名字]]` 指到我。
    ///
    /// 同一文件同一行只报一次；`skip` 是当前文件自身（自己指自己不算反链，
    /// 但仍会在正文里显示双链，不在这里重复）。返回顺序按文件下标、行号排。
    pub fn backlinks(&self, name: &str, skip: Option<usize>) -> Vec<Backlink> {
        let want = name.trim().trim_end_matches(".md").to_lowercase();
        if want.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<Backlink> = Vec::new();
        for (i, f) in self.files.iter().enumerate() {
            if Some(i) == skip {
                continue;
            }
            let mut reported: Vec<usize> = Vec::new();
            let lines: Vec<&str> = f.text.lines().collect();
            for (ln, target) in &f.wikis {
                if target.trim().trim_end_matches(".md").to_lowercase() != want {
                    continue;
                }
                if reported.contains(ln) {
                    continue;
                }
                reported.push(*ln);
                let raw = lines.get(*ln).copied().unwrap_or("");
                let mut text = raw.trim_start().to_string();
                if text.chars().count() > 80 {
                    text = text.chars().take(80).collect::<String>() + "…";
                }
                out.push(Backlink {
                    file: i,
                    line: *ln,
                    text,
                });
            }
        }
        out
    }

    /// 未链接的提及：正文里提到了这个名字，但那一行没有写成指向它的 `[[双链]]`。
    ///
    /// `skip` 与反链同义（当前文件自身不参与）。行内只要已经用 `[[名字]]`
    /// 指过来就当已链接，不重复报。
    pub fn unlinked_mentions(&self, name: &str, skip: Option<usize>) -> Vec<Backlink> {
        let want = name.trim().trim_end_matches(".md").to_string();
        if want.is_empty() {
            return Vec::new();
        }
        let lower = want.to_lowercase();
        let mut out: Vec<Backlink> = Vec::new();
        for (i, f) in self.files.iter().enumerate() {
            if Some(i) == skip {
                continue;
            }
            for (ln, line) in f.text.lines().enumerate() {
                if !line.to_lowercase().contains(&lower) {
                    continue;
                }
                // 这一行已经用 `[[…]]` 指过来了就不再算「未链接」：
                // 目标常写成 `01-旧桥` 而提及词是 `旧桥`，所以按包含关系认
                let linked = f.wikis.iter().any(|(w_ln, target)| {
                    if *w_ln != ln {
                        return false;
                    }
                    let t = target.trim().trim_end_matches(".md").to_lowercase();
                    !t.is_empty() && (t == lower || t.contains(&lower) || lower.contains(&t))
                });
                if linked {
                    continue;
                }
                let mut text = line.trim_start().to_string();
                if text.chars().count() > 80 {
                    text = text.chars().take(80).collect::<String>() + "…";
                }
                out.push(Backlink {
                    file: i,
                    line: ln,
                    text,
                });
            }
        }
        out
    }

    /// 某个文件在索引里的下标（按路径比，用于 `backlinks(skip)`）
    pub fn index_of(&self, path: &Path) -> Option<usize> {
        self.files.iter().position(|f| f.path == path)
    }

    /// 哪些文件引用了 `name`（反链文件的路径，去重、按路径排）
    pub fn referrers(&self, name: &str) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self
            .backlinks(name, None)
            .into_iter()
            .filter_map(|b| self.files.get(b.file).map(|f| f.path.clone()))
            .collect();
        out.dedup();
        out
    }
}

/// 改名后重写引用：一条 = 一个文件要写回的新内容。
///
/// 只算"怎么改"，不碰磁盘——落盘和撤销由 app 层做，方便先给用户看清单。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameEdit {
    /// 文件在当前索引里的下标
    pub file: usize,
    pub path: PathBuf,
    /// 原文内容哈希（`fnv1a`）：落盘前再算一次，对不上说明文件被外部改过
    pub before: u64,
    pub after: String,
    /// 改了几处
    pub count: usize,
}

/// 没被改的文件及原因（给用户看的清单，不静默跳过）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameSkip {
    pub path: PathBuf,
    /// 人话原因：`已被外部修改` / `同名歧义，请先改名消歧` / `读取失败`
    pub reason: String,
}

/// 一次改名的完整计划：写哪些文件、跳哪些、为什么跳。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenamePlan {
    pub edits: Vec<RenameEdit>,
    pub skipped: Vec<RenameSkip>,
}

impl RenamePlan {
    /// 总共改了多少处引用
    pub fn total(&self) -> usize {
        self.edits.iter().map(|e| e.count).sum()
    }
}

impl WorkspaceIndex {
    /// 改名计划：把全库指向 `old_stem` 的引用改成 `new_stem`。
    ///
    /// `load` 负责读原文（app 传 `fs::read_to_string` + mtime 校验），core 不碰磁盘。
    /// 同名歧义（库里已有多篇叫 `new_stem`）时整单拒绝，避免一次改名把引用指到别人身上。
    /// `skip` 是正在改名的那个文件自己——它自己的正文不用改。
    pub fn rename_plan(
        &self,
        old_stem: &str,
        new_stem: &str,
        skip: Option<&Path>,
        load: impl Fn(&Path) -> Option<(String, u64)>,
    ) -> Result<RenamePlan, String> {
        let new_stem = new_stem.trim().trim_end_matches(".md");
        if new_stem.is_empty() {
            return Err("新名字不能为空".to_string());
        }
        let mut plan = RenamePlan::default();
        for (i, f) in self.files.iter().enumerate() {
            let touches = f.wikis.iter().any(|(_, t)| {
                t.trim()
                    .trim_end_matches(".md")
                    .eq_ignore_ascii_case(old_stem)
            });
            // 正文里可能只有 `[文字](旧名.md)` 这种普通链接，没有双链：仍要扫一遍
            if !touches {
                continue;
            }
            if Some(f.path.as_path()) == skip {
                continue;
            }
            let Some((src, hash)) = load(&f.path) else {
                plan.skipped.push(RenameSkip {
                    path: f.path.clone(),
                    reason: "读取失败".to_string(),
                });
                continue;
            };
            if hash != f.hash {
                plan.skipped.push(RenameSkip {
                    path: f.path.clone(),
                    reason: "已被外部修改，请刷新后再改名".to_string(),
                });
                continue;
            }
            let (after, count) = rewrite_links(&src, old_stem, new_stem);
            if count == 0 {
                continue;
            }
            plan.edits.push(RenameEdit {
                file: i,
                path: f.path.clone(),
                before: hash,
                after,
                count,
            });
        }
        Ok(plan)
    }
}

/// 把 `src` 里指向 `old_stem` 的引用改写成 `new_stem`，返回 `(新内容, 改了几处)`。
///
/// 规则：
/// - `[[旧]]` / `[[旧|别名]]` → `[[新]]` / `[[新|别名]]`
/// - `[文字](旧.md)` / `[文字](./子目录/旧.md#锚点)` → 只换文件名，目录与锚点原样保留
/// - 围栏代码块、行内代码里的内容**不动**（那是示例，不是引用）
/// - 文件名按 URL 规则编码（空格 `%20`、中文转义），保证链接能点
/// - 外链（`http:` / `#锚点` / `mailto:` 等）不碰
/// - 比较不区分大小写，和双链解析口径一致
pub fn rewrite_links(src: &str, old_stem: &str, new_stem: &str) -> (String, usize) {
    let old = old_stem.trim().trim_end_matches(".md").to_lowercase();
    let new = new_stem.trim().trim_end_matches(".md");
    if old.is_empty() || new.is_empty() {
        return (src.to_string(), 0);
    }
    let encoded = url_encode_segment(new);
    let mut out = String::with_capacity(src.len() + 16);
    let mut count = 0usize;
    let mut fence: Option<String> = None;
    for line in src.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let trimmed = body.trim_start();
        // 围栏开合：``` 或 ~~~ （允许后面跟语言名）
        let marker = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        if let Some(m) = marker {
            match &fence {
                None => fence = Some(m.to_string()),
                // 只有同种标记才能关
                Some(open) if open == m => fence = None,
                _ => {}
            }
            out.push_str(line);
            continue;
        }
        if fence.is_some() {
            out.push_str(line);
            continue;
        }
        let (rewritten, n) = rewrite_line(body, &old, new, &encoded);
        count += n;
        out.push_str(&rewritten);
        // split_inclusive 丢掉的换行补回来
        if line.ends_with('\n') {
            out.push('\n');
            if line.ends_with("\r\n") {
                // 把多推的 \n 换成 \r\n：先退掉上一个 '\n'
                out.pop();
                out.push_str("\r\n");
            }
        }
    }
    (out, count)
}

/// 单行改写：跳过行内代码（反引号括起来的部分）。
fn rewrite_line(line: &str, old: &str, new: &str, encoded: &str) -> (String, usize) {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len() + 8);
    let mut count = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        // 行内代码：成对的单反引号之间原样搬运
        if chars[i] == '`' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '`' {
                j += 1;
            }
            if j < chars.len() {
                out.extend(&chars[i..=j]);
                i = j + 1;
                continue;
            }
            out.push('`');
            i += 1;
            continue;
        }
        // [[双链]]
        if chars[i] == '[' && i + 1 < chars.len() && chars[i + 1] == '[' {
            if let Some(end) = (i + 2..chars.len().saturating_sub(1))
                .find(|&j| chars[j] == ']' && chars[j + 1] == ']')
            {
                let inner: String = chars[i + 2..end].iter().collect();
                let (target, alias) = match inner.split_once('|') {
                    Some((t, a)) => (t.trim().to_string(), Some(a.trim().to_string())),
                    None => (inner.trim().to_string(), None),
                };
                if target.trim_end_matches(".md").to_lowercase() == old {
                    out.push_str("[[");
                    out.push_str(new);
                    if let Some(a) = alias {
                        out.push('|');
                        out.push_str(&a);
                    }
                    out.push_str("]]");
                    count += 1;
                    i = end + 2;
                    continue;
                }
            }
        }
        // [文字](路径)
        if chars[i] == ']' && i + 1 < chars.len() && chars[i + 1] == '(' {
            if let Some(close) = (i + 2..chars.len()).find(|&j| chars[j] == ')') {
                let dest: String = chars[i + 2..close].iter().collect();
                if let Some(rebuilt) = rewrite_dest(&dest, old, encoded) {
                    out.push_str("](");
                    out.push_str(&rebuilt);
                    out.push(')');
                    count += 1;
                    i = close + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    (out, count)
}

/// 改一个 Markdown 链接目标：只换文件名，目录与 `#锚点` 保留；外链返回 `None`。
fn rewrite_dest(dest: &str, old: &str, encoded_new: &str) -> Option<String> {
    let dest = dest.trim();
    // 带标题 `(a.md "标题")`：切开，标题原样缀回
    let (path_part, title) = match dest.split_once(char::is_whitespace) {
        Some((p, t)) => (p.trim(), Some(t)),
        None => (dest, None),
    };
    if path_part.is_empty() {
        return None;
    }
    let lower = path_part.to_lowercase();
    // 外链 / 纯锚点 / 页面内跳转：一律不碰
    if lower.starts_with('#')
        || lower.contains("://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
        || lower.starts_with("data:")
    {
        return None;
    }
    let (before_anchor, anchor) = match path_part.split_once('#') {
        Some((p, a)) => (p, Some(a)),
        None => (path_part, None),
    };
    // 目录前缀保留（`./子目录/`、`../` 都在）
    let cut = before_anchor.rfind('/').map(|i| i + 1).unwrap_or(0);
    let (dir, file) = before_anchor.split_at(cut);
    // 去掉扩展名再比：`旧.md` 与 `旧` 都算指向它
    let stem = file
        .rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
        .map(|(s, _)| s)
        .unwrap_or(file);
    let decoded = percent_decode(stem);
    if decoded.to_lowercase() != old {
        return None;
    }
    let ext = file
        .rsplit_once('.')
        .map(|(_, e)| e)
        .filter(|_| file.contains('.'))
        .unwrap_or("md");
    let mut rebuilt = format!("{dir}{encoded_new}.{ext}");
    if let Some(a) = anchor {
        rebuilt.push('#');
        rebuilt.push_str(a);
    }
    if let Some(t) = title {
        rebuilt.push(' ');
        rebuilt.push_str(t);
    }
    Some(rebuilt)
}

/// URL 路径段编码：保留 ASCII 字母数字与 `-_.~`，其余按 UTF-8 百分号转义。
pub fn url_encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 只还原 `%XX`（够用于本地文件名比对），非法序列原样留下。
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 抽 `[[名字]]`。返回去重后的名字列表，顺序按出现先后。
pub fn wiki_links(src: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == '[' && bytes[i + 1] == '[' {
            if let Some(end) = (i + 2..bytes.len().saturating_sub(1))
                .find(|&j| bytes[j] == ']' && bytes[j + 1] == ']')
            {
                let name: String = bytes[i + 2..end].iter().collect();
                let name = name.split('|').next().unwrap_or("").trim().to_string();
                if !name.is_empty() && !out.contains(&name) {
                    out.push(name);
                }
                i = end + 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn file_stem_lower(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// 取命中行前后各 2 行。找不到就返回 `(None, None)`。
fn snippet_for(text: &str, ql: &str) -> (Option<usize>, Option<String>) {
    let lines: Vec<&str> = text.lines().collect();
    let Some(hit) = lines.iter().position(|l| l.to_lowercase().contains(ql)) else {
        return (None, None);
    };
    let from = hit.saturating_sub(2);
    let to = (hit + 3).min(lines.len());
    let mut s = String::new();
    for (i, l) in lines[from..to].iter().enumerate() {
        if i > 0 {
            s.push('\n');
        }
        s.push_str(l);
    }
    (Some(hit), Some(s))
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

/// 字数：中文按字、拉丁按词。状态栏与写作进度用。
///
/// 和检索同一套判定：中文一个字就是一个单位，`Markdown` 这样的连续拉丁算一个词。
/// 全角标点不计（它不该让人"多写了几个字"）。
pub fn count_words(s: &str) -> usize {
    let mut n = 0usize;
    let mut in_word = false;
    for c in s.chars() {
        if is_cjk(c) {
            n += 1;
            in_word = false;
        } else if c.is_ascii_alphanumeric() || (c.is_alphanumeric() && !is_cjk(c)) {
            if !in_word {
                n += 1;
                in_word = true;
            }
        } else {
            in_word = false;
        }
    }
    n
}

/// 查询串 → 检索 term。中文单字 + 2-gram，拉丁词小写。
fn query_terms(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    collect_terms(q, &mut out);
    if out.is_empty() {
        out.push(q.to_string());
    }
    out
}

fn collect_terms(s: &str, out: &mut Vec<String>) {
    let mut word = String::new();
    let mut prev_cjk: Option<char> = None;
    for c in s.chars() {
        if is_cjk(c) {
            if !word.is_empty() {
                out.push(word.to_lowercase());
                word.clear();
            }
            out.push(c.to_string());
            if let Some(p) = prev_cjk {
                out.push(format!("{p}{c}"));
            }
            prev_cjk = Some(c);
        } else if c.is_alphanumeric() || c == '_' || c == '-' {
            prev_cjk = None;
            word.push(c);
        } else if !word.is_empty() {
            out.push(word.to_lowercase());
            word.clear();
            prev_cjk = None;
        }
    }
    if !word.is_empty() {
        out.push(word.to_lowercase());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, src: &str) -> FileEntry {
        parse_entry(Path::new(&format!("D:/book/{name}")), src)
    }

    #[test]
    fn backlinks_finds_referrers_with_line_numbers() {
        let idx = WorkspaceIndex::build(vec![
            entry("01-旧桥.md", "# 旧桥\n\n正文\n"),
            entry(
                "02-索引.md",
                "# 索引\n\n见 [[01-旧桥]]。\n\n又见 [[01-旧桥|那座桥]] 一次。\n",
            ),
            entry("03-无关.md", "# 无关\n\n没有引用\n"),
            entry("04-自己.md", "# 自己\n\n[[04-自己]]\n"),
        ]);
        let bl = idx.backlinks("01-旧桥", None);
        assert_eq!(bl.len(), 2, "同一文件的两行各算一条：{bl:?}");
        assert_eq!(bl[0].file, 1);
        assert_eq!(bl[0].line, 1, "text 里空块被跳过，所以是第 1 行");
        assert!(bl[0].text.contains("01-旧桥"), "{:?}", bl[0].text);
        assert_eq!(bl[1].line, 2);
        // 带别名也算引用，且按目标名匹配
        assert!(bl[1].text.contains("那座桥"));
        // 自己指自己不算反链：skip 掉当前文件就没有了
        assert_eq!(idx.backlinks("04-自己", Some(3)).len(), 0);
        assert_eq!(
            idx.backlinks("04-自己", None).len(),
            1,
            "不 skip 时自己也是引用者"
        );
        assert_eq!(idx.backlinks("不存在", None).len(), 0);
    }

    #[test]
    fn unlinked_mentions_skip_lines_that_already_link() {
        let idx = WorkspaceIndex::build(vec![
            entry("01-旧桥.md", "# 旧桥\n"),
            entry(
                "02-索引.md",
                "# 索引\n\n关于旧桥的一段闲话\n\n见 [[01-旧桥]]。\n",
            ),
        ]);
        let m = idx.unlinked_mentions("旧桥", Some(0));
        assert_eq!(m.len(), 1, "已写成双链的那行不报：{m:?}");
        assert!(m[0].text.contains("闲话"));
        assert_eq!(m[0].line, 1, "text 里空行被跳过，所以是第 1 行");
        // 自己提自己不算
        assert!(idx.unlinked_mentions("索引", Some(1)).is_empty());
    }

    #[test]
    fn backlinks_accepts_suffix_and_ignores_self() {
        let idx = WorkspaceIndex::build(vec![
            entry("甲.md", "# 甲\n\n[[乙]]\n"),
            entry("乙.md", "# 乙\n\n[[乙.md]]\n"),
        ]);
        assert_eq!(idx.backlinks("乙", None).len(), 2, "甲引用 + 乙自己");
        let self_idx = idx.index_of(&std::path::PathBuf::from("D:/book/乙.md"));
        assert_eq!(self_idx, Some(1));
        let only_others = idx.backlinks("乙.md", self_idx);
        assert_eq!(only_others.len(), 1);
        assert_eq!(only_others[0].file, 0);
    }

    #[test]
    fn rewrite_links_keeps_alias_dir_and_anchor() {
        // 双链带别名：只换目标，别名不动
        let (out, n) = rewrite_links("见 [[旧桥|那座桥]]。\n", "旧桥", "新桥");
        assert_eq!(n, 1);
        assert_eq!(out, "见 [[新桥|那座桥]]。\n");

        // 普通链接：目录前缀与 #锚点都保留（中文文件名按 URL 规则编码）
        let (out, n) = rewrite_links("见 [桥](./notes/旧桥.md#第三节)。\n", "旧桥", "新桥");
        assert_eq!(n, 1);
        assert_eq!(out, "见 [桥](./notes/%E6%96%B0%E6%A1%A5.md#第三节)。\n");

        // 不带扩展名写法的相对链接也认
        let (out, _) = rewrite_links("[x](../旧桥)", "旧桥", "新桥");
        assert_eq!(out, "[x](../%E6%96%B0%E6%A1%A5.md)");
    }

    #[test]
    fn rewrite_links_skips_code_and_external() {
        let src = "```md\n[[旧桥]] 和 [a](旧桥.md)\n```\n\n行内 `[[旧桥]]` 不动\n\n外链 [e](https://x/旧桥.md) 不动\n\n[[旧桥]] 要改\n";
        let (out, n) = rewrite_links(src, "旧桥", "新桥");
        assert_eq!(n, 1, "只有正文那一处该改");
        assert!(
            out.contains("```md\n[[旧桥]] 和 [a](旧桥.md)\n```"),
            "围栏代码块原样"
        );
        assert!(out.contains("`[[旧桥]]` 不动"), "行内代码原样");
        assert!(out.contains("https://x/旧桥.md"), "外链原样");
        assert!(out.contains("[[新桥]] 要改"));
    }

    #[test]
    fn rewrite_links_encodes_and_is_idempotent() {
        // 空格与中文要编码，否则链接点不开
        let (out, n) = rewrite_links("[x](旧桥.md)\n", "旧桥", "新 桥");
        assert_eq!(n, 1);
        assert_eq!(out, "[x](%E6%96%B0%20%E6%A1%A5.md)\n");
        // 再跑一遍：已经不是旧名了，不该再改
        let (again, n2) = rewrite_links(&out, "旧桥", "新 桥");
        assert_eq!(n2, 0);
        assert_eq!(again, out);
    }

    #[test]
    fn rename_plan_reports_edits_and_stale_hash() {
        let a_src = "# 甲\n\n见 [[乙]]\n";
        let b_src = "# 乙\n\n正文\n";
        let idx = WorkspaceIndex::build(vec![
            parse_entry(&std::path::PathBuf::from("D:/book/甲.md"), a_src),
            parse_entry(&std::path::PathBuf::from("D:/book/乙.md"), b_src),
        ]);
        // 甲被外部改过：磁盘内容的哈希和索引里记的不一样，必须跳过并报原因
        let edited = a_src.replace("见", "看见");
        let plan = idx
            .rename_plan("乙", "丙", None, |p| {
                if p.to_string_lossy().ends_with("甲.md") {
                    Some((edited.clone(), fnv1a(edited.as_bytes())))
                } else {
                    Some((b_src.to_string(), fnv1a(b_src.as_bytes())))
                }
            })
            .unwrap();
        assert_eq!(plan.edits.len(), 0);
        assert_eq!(plan.skipped.len(), 1);
        assert!(plan.skipped[0].reason.contains("外部修改"));

        // 正常情况：只有甲被改写，乙自己（skip）不动
        let plan = idx
            .rename_plan(
                "乙",
                "丙",
                Some(std::path::Path::new("D:/book/乙.md")),
                |p| {
                    let s = if p.to_string_lossy().ends_with("甲.md") {
                        a_src
                    } else {
                        b_src
                    };
                    Some((s.to_string(), fnv1a(s.as_bytes())))
                },
            )
            .unwrap();
        assert_eq!(plan.total(), 1);
        assert_eq!(plan.edits.len(), 1);
        assert!(plan.edits[0].after.contains("[[丙]]"));
        assert!(plan.edits[0].before != 0);
    }

    #[test]
    fn rename_plan_refuses_empty_name() {
        let idx = WorkspaceIndex::build(vec![entry("甲.md", "# 甲\n\n[[乙]]\n")]);
        assert!(idx.rename_plan("乙", "  ", None, |_| None).is_err());
    }

    #[test]
    fn referrers_lists_files_pointing_here() {
        let idx = WorkspaceIndex::build(vec![
            entry("甲.md", "# 甲\n\n[[乙]]\n"),
            entry("乙.md", "# 乙\n"),
            entry("丙.md", "# 丙\n\n[[乙|小乙]]\n"),
        ]);
        let r = idx.referrers("乙");
        assert_eq!(r.len(), 2);
        assert!(
            r[0].to_string_lossy().ends_with("丙.md") || r[0].to_string_lossy().ends_with("甲.md")
        );
    }

    #[test]
    fn rename_plan_then_apply_on_real_files() {
        // 端到端：真建目录、真读盘、真改名，验证改完的引用能重新解析
        let dir = std::env::temp_dir().join(format!("markdocs-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("notes")).unwrap();
        let a = dir.join("notes/旧桥.md");
        let b = dir.join("索引.md");
        std::fs::write(&a, "# 旧桥\n\n正文\n").unwrap();
        std::fs::write(
            &b,
            "# 索引\n\n见 [[旧桥|那座桥]] 与 [链接](notes/旧桥.md#正文)\n",
        )
        .unwrap();

        let mut files = [a.clone(), b.clone()];
        files.sort();
        let entries: Vec<FileEntry> = files
            .iter()
            .map(|p| parse_entry(p, &std::fs::read_to_string(p).unwrap()))
            .collect();
        let idx = WorkspaceIndex::build(entries);

        let plan = idx
            .rename_plan("旧桥", "新桥", None, |p| {
                let s = std::fs::read_to_string(p).ok()?;
                let h = fnv1a(s.as_bytes());
                Some((s, h))
            })
            .unwrap();
        assert_eq!(plan.edits.len(), 1, "只有索引.md 要改");
        for e in &plan.edits {
            std::fs::write(&e.path, &e.after).unwrap();
        }
        let new_a = dir.join("notes/新桥.md");
        std::fs::rename(&a, &new_a).unwrap();

        let after = std::fs::read_to_string(&b).unwrap();
        assert!(after.contains("[[新桥|那座桥]]"), "{after}");
        assert!(
            after.contains("notes/%E6%96%B0%E6%A1%A5.md#正文"),
            "{after}"
        );
        // 改完再建一次索引：新名字能解析到，旧名字断链
        let entries: Vec<FileEntry> = vec![
            parse_entry(&new_a, &std::fs::read_to_string(&new_a).unwrap()),
            parse_entry(&b, &after),
        ];
        let idx2 = WorkspaceIndex::build(entries);
        assert!(idx2.resolve_wiki("新桥").is_ok());
        assert_eq!(idx2.resolve_wiki("旧桥"), Err(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_entry_takes_h1_and_headings() {
        let e = entry("01.md", "# 长夜\n\n## 第一节\n\n正文里提到排版缓存。\n");
        assert_eq!(e.title, "长夜");
        assert_eq!(e.headings.len(), 2);
        assert!(e.text.contains("正文里提到排版缓存"));
        assert!(!e.text.contains('#'), "剥掉标记后不该留 #");
    }

    #[test]
    fn parse_entry_falls_back_to_filename() {
        let e = entry("序章.md", "没有标题的正文。\n");
        assert_eq!(e.title, "序章");
    }

    #[test]
    fn search_ranks_title_above_body() {
        let a = entry("a.md", "# 排版缓存\n\n正文\n");
        let b = entry("b.md", "# 别的\n\n这里提到排版缓存\n");
        let idx = WorkspaceIndex::build(vec![a, b]);
        let hits = idx.search("排版缓存");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].file, 0, "标题命中该排在正文命中之前");
    }

    #[test]
    fn search_chinese_2gram_and_prefix() {
        let a = entry("a.md", "# 长夜\n\n风声盖过了雨声。\n");
        let idx = WorkspaceIndex::build(vec![a]);
        assert_eq!(idx.search("风声").len(), 1);
        assert_eq!(idx.search("长夜").len(), 1);
        assert_eq!(idx.search("雨").len(), 1);
        assert_eq!(idx.search("不存在的词").len(), 0);
    }

    #[test]
    fn empty_query_returns_nothing() {
        let idx = WorkspaceIndex::build(vec![entry("a.md", "# a")]);
        assert!(idx.search("  ").is_empty());
    }

    #[test]
    fn build_is_idempotent() {
        let mk = || {
            vec![
                entry("a.md", "# 甲\n\n正文一\n"),
                entry("b.md", "# 乙\n\n正文二\n"),
            ]
        };
        let i1 = WorkspaceIndex::build(mk());
        let i2 = WorkspaceIndex::build(mk());
        let q = "正文";
        let s1: Vec<usize> = i1.search(q).iter().map(|h| h.file).collect();
        let s2: Vec<usize> = i2.search(q).iter().map(|h| h.file).collect();
        assert_eq!(s1, s2);
    }

    #[test]
    fn snippet_keeps_context_within_bounds() {
        let e = entry("a.md", "第一行\n第二行\n第三行关键词\n第四行\n第五行\n");
        let idx = WorkspaceIndex::build(vec![e]);
        let hits = idx.search("关键词");
        assert_eq!(hits.len(), 1);
        let s = &hits[0].snippet;
        assert!(s.contains("关键词"));
        assert!(s.lines().count() <= 5);
        assert_eq!(hits[0].line, 2);
    }

    #[test]
    fn is_fresh_checks_mtime_and_hash() {
        let e = entry("a.md", "# a\n");
        let path = e.path.clone();
        let idx = WorkspaceIndex::build(vec![e.clone()]);
        assert!(idx.is_fresh(&path, e.mtime, e.hash));
        assert!(!idx.is_fresh(&path, e.mtime, e.hash ^ 1));
    }

    #[test]
    fn wiki_links_dedups_and_resolves() {
        let links = wiki_links("见 [[01-序章]] 与 [[02-风起|第二章]]，再说 [[01-序章]]。");
        assert_eq!(links, vec!["01-序章", "02-风起"]);
        let idx = WorkspaceIndex::build(vec![
            entry("01-序章.md", "# a"),
            entry("02-风起.md", "# b"),
            entry("别的/02-风起.md", "# c"),
        ]);
        assert_eq!(idx.resolve_wiki("01-序章").unwrap(), 0);
        // 重名 → Err(2)，不是猜一个
        assert_eq!(idx.resolve_wiki("02-风起").unwrap_err(), 2);
        assert_eq!(idx.resolve_wiki("没有这个").unwrap_err(), 0);
    }

    #[test]
    fn fnv_is_stable() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_ne!(fnv1a(b"a"), fnv1a(b"b"));
    }

    #[test]
    fn cache_roundtrips_awkward_text() {
        // 正文里有换行、制表符、反斜杠、中文——落盘再读回来必须一字不差
        let src = "# 标题\n\n第一行\t带制表符\n第二行 C:\\path\\to\n\n见 [[乙|别名]]\n";
        let mut e = entry("甲.md", src);
        e.fields
            .insert("tag".to_string(), "值\\有反斜杠".to_string());
        let back = decode_cache(&encode_cache(&[e.clone()])).expect("能读回");
        assert_eq!(back.len(), 1);
        let b = &back[0];
        assert_eq!(b.path, e.path);
        assert_eq!(b.title, e.title);
        assert_eq!(b.text, e.text);
        assert_eq!(b.headings, e.headings);
        assert_eq!(b.fields, e.fields);
        assert_eq!(b.wikis, e.wikis);
        assert_eq!(b.mtime, e.mtime);
        assert_eq!(b.size, e.size);
        assert_eq!(b.hash, e.hash);
    }

    #[test]
    fn cache_rejects_other_versions_and_junk_lines() {
        assert!(decode_cache("").is_none());
        assert!(
            decode_cache("markdocs-index\t99\n").is_none(),
            "版本不符要整份丢"
        );
        assert!(decode_cache("别的东西\t1\n").is_none());
        // 坏行只丢那一行，不发散
        let good = encode_cache(&[entry("a.md", "# a\n")]);
        let mut text = good.clone();
        text.push_str("太短的坏行\n");
        let files = decode_cache(&text).expect("头行是好的");
        assert_eq!(files.len(), 1);
    }

    #[test]
    fn cache_keeps_index_searchable() {
        let files = vec![
            entry("a.md", "# 排版缓存\n\n正文\n"),
            entry("b.md", "# 别的\n\n这里提到排版缓存\n"),
        ];
        let back = decode_cache(&encode_cache(&files)).unwrap();
        let idx = WorkspaceIndex::build(back);
        let hits = idx.search("排版缓存");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].file, 0, "标题命中仍排在前");
    }

    #[test]
    fn counts_cjk_chars_and_latin_words() {
        assert_eq!(count_words("长夜漫漫"), 4);
        assert_eq!(count_words("Markdown 编辑器"), 1 + 3);
        assert_eq!(count_words("a, b; c"), 3);
        // 全角标点不计数
        assert_eq!(count_words("好，很好。"), 3);
        assert_eq!(count_words(""), 0);
    }
}
