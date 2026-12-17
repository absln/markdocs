//! 导出侧的输入模型：`Book`（一本书）/ `Chapter`（一章）/ `BookImage`（已解析到的图片字节）。
//!
//! 为什么不让导出模块直接读文件系统：
//! - 导出全部是**纯函数**：同样的 `Book` 得到同样的产物，可在单测里逐字节/逐条目断言；
//! - 文件系统遍历（项目根探测、图片递归查找、章节顺序）由 app 层做好再传进来，
//!   导出层不碰磁盘，也就**不可能改写用户的 `.md`**。
//!
//! 这里还放三样导出各格式共用的小工具：
//! - `WikiTable`：`[[名称]]` → 章节下标的唯一性解析（裸名、重名即歧义）；
//! - `BundledImages`：把 `Book.images` 解析成"要打进包里的资源 + 各种 md url 到资源的映射"；
//! - `wiki_spans`：在纯文本里切出 `[[目标|显示]]` 区间（渲染与导出前检查共用同一套切法）。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use crate::model::{BlockKind, Document};

#[derive(Clone, Debug, PartialEq)]
pub struct BookImage {
    /// 这张图在项目里被解析出的 URL（与 markdown 里写的 URL 可能差 `./`、目录前缀）
    pub url: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Chapter {
    /// 章节显示名（导航、目录、EPUB nav 用）
    pub title: String,
    /// 源 `.md` 路径：只用于确定性、告警定位，导出流程绝不写它
    pub source_path: PathBuf,
    pub doc: Document,
}

impl Chapter {
    pub fn new(title: impl Into<String>, source_path: impl Into<PathBuf>, doc: Document) -> Self {
        Chapter {
            title: title.into(),
            source_path: source_path.into(),
            doc,
        }
    }

    /// 从 Markdown 源码直接建一章（单测、示例与将来的按项目建书都走这里）。
    pub fn from_markdown(
        title: impl Into<String>,
        source_path: impl Into<PathBuf>,
        markdown: &str,
    ) -> Self {
        let doc = crate::editor::Editor::from_markdown(markdown).doc;
        Chapter::new(title, source_path, doc)
    }

    /// 文件名去扩展名（`[[裸名]]` 按它匹配）
    pub fn stem(&self) -> Option<String> {
        self.source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
    }

    /// 章节显示名：`title` 为空时取首个标题块，再没有就「第 N 章」（`idx` 为 0 起）。
    pub fn display_title(&self, idx: usize) -> String {
        let t = self.title.trim();
        if !t.is_empty() {
            return t.to_string();
        }
        for b in &self.doc.blocks {
            if matches!(b.kind, BlockKind::Heading(_)) && !b.text.trim().is_empty() {
                return b.text.trim().to_string();
            }
        }
        format!("第 {} 章", idx + 1)
    }
}

#[derive(Clone, Debug)]
pub struct Book {
    pub title: String,
    pub author: String,
    /// BCP 47，默认 `zh-CN`
    pub language: String,
    /// `project.md` 的扁平 `key: value` 元数据（简介、封面等），按 key 字典序保证输出稳定
    pub meta: BTreeMap<String, String>,
    pub chapters: Vec<Chapter>,
    /// 已解析到的图片资源；md 里写的 URL 由 `resolve_image` 规则对应到其中一项
    pub images: Vec<BookImage>,
}

impl Default for Book {
    fn default() -> Self {
        Book {
            title: String::new(),
            author: String::new(),
            language: "zh-CN".to_string(),
            meta: BTreeMap::new(),
            chapters: Vec::new(),
            images: Vec::new(),
        }
    }
}

impl Book {
    pub fn new(title: impl Into<String>) -> Self {
        Book {
            title: title.into(),
            ..Book::default()
        }
    }

    pub fn with_author(mut self, author: impl Into<String>) -> Self {
        self.author = author.into();
        self
    }

    pub fn with_meta(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.meta.insert(key.into(), value.into());
        self
    }

    pub fn push_chapter(
        &mut self,
        title: impl Into<String>,
        source_path: impl Into<PathBuf>,
        markdown: &str,
    ) -> usize {
        self.chapters
            .push(Chapter::from_markdown(title, source_path, markdown));
        self.chapters.len() - 1
    }

    pub fn push_image(&mut self, url: impl Into<String>, bytes: impl Into<Vec<u8>>) -> usize {
        self.images.push(BookImage {
            url: url.into(),
            bytes: bytes.into(),
        });
        self.images.len() - 1
    }

    /// 书名：`title` 为空时回退 `meta` 里的 `书名` / `title`，再空就 `未命名书籍`
    pub fn effective_title(&self) -> String {
        let t = self.title.trim();
        if !t.is_empty() {
            return t.to_string();
        }
        for key in ["书名", "title", "Title"] {
            if let Some(v) = self.meta.get(key) {
                if !v.trim().is_empty() {
                    return v.trim().to_string();
                }
            }
        }
        "未命名书籍".to_string()
    }

    /// 作者：`author` 字段优先，其次 `meta` 里的 `作者` / `author`
    pub fn effective_author(&self) -> String {
        let a = self.author.trim();
        if !a.is_empty() {
            return a.to_string();
        }
        for key in ["作者", "author", "Author"] {
            if let Some(v) = self.meta.get(key) {
                if !v.trim().is_empty() {
                    return v.trim().to_string();
                }
            }
        }
        String::new()
    }

    /// 简介：`meta` 里 `简介` / `description` / `desc`
    pub fn description(&self) -> Option<&str> {
        for key in ["简介", "description", "desc"] {
            if let Some(v) = self.meta.get(key) {
                if !v.trim().is_empty() {
                    return Some(v.trim());
                }
            }
        }
        None
    }

    /// 封面图的原始 URL（`meta` 里 `封面` / `cover`）
    pub fn cover_url(&self) -> Option<&str> {
        for key in ["封面", "cover", "Cover"] {
            if let Some(v) = self.meta.get(key) {
                if !v.trim().is_empty() {
                    return Some(v.trim());
                }
            }
        }
        None
    }
}

/// 导出的目标形态。所有形态都是**本地生成物**，不改写任何源 `.md`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// 单文件 HTML（内嵌图片，可离线打开/打印）
    Html,
    /// Word `.docx`
    Docx,
    /// EPUB 3 电子书
    Epub,
    /// 多页静态站点文件夹（`index.html` + `chapters/` + `assets/`）
    Site,
}

/// 一次导出的产物。
///
/// `files` 的路径都是相对导出根（或包内路径）：
/// - `Html` → `index.html`
/// - `Docx` → `<书名>.docx`
/// - `Epub` → `<书名>.epub`
/// - `Site` → `index.html`、`chapters/ch-01.html`、`assets/...`、`style.css`
#[derive(Clone, Debug, Default)]
pub struct ExportBundle {
    pub files: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<String>,
}

impl ExportBundle {
    pub fn push(&mut self, path: impl Into<String>, data: impl Into<Vec<u8>>) {
        self.files.push((path.into(), data.into()));
    }

    pub fn push_text(&mut self, path: impl Into<String>, text: impl Into<String>) {
        self.files.push((path.into(), text.into().into_bytes()));
    }

    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, d)| d.as_slice())
    }

    pub fn get_text(&self, path: &str) -> Option<&str> {
        self.get(path).and_then(|b| std::str::from_utf8(b).ok())
    }

    pub fn paths(&self) -> Vec<&str> {
        self.files.iter().map(|(p, _)| p.as_str()).collect()
    }
}

/// 文件名安全化：保留字母数字（含中文）、`-`、`_`、`.`，其余压成 `-`。
pub(crate) fn safe_stem(s: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in s.trim().chars() {
        if c.is_alphanumeric() || c == '_' || c == '.' {
            out.push(c);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let out = out.trim_matches(|c: char| c == '-' || c == '.').to_string();
    if out.is_empty() {
        "book".to_string()
    } else {
        out
    }
}

// ---------------------------------------------------------------------------
// wiki 链接
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WikiSpan {
    pub start: usize,
    pub end: usize,
    pub target: String,
    pub display: String,
}

/// 在一段纯文本里切出 `[[目标]]` / `[[目标|显示]]`。
///
/// 只认单行、非空、目标不含方括号的写法；其余原样留在文本里（不猜、不吞字符）。
pub(crate) fn wiki_spans(text: &str) -> Vec<WikiSpan> {
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < text.len() {
        let Some(rel) = text[i..].find("[[") else {
            break;
        };
        let start = i + rel;
        let after = start + 2;
        if after > text.len() {
            break;
        }
        let Some(close_rel) = text[after..].find("]]") else {
            break;
        };
        let close = after + close_rel;
        let end = close + 2;
        let inner = &text[after..close];
        if !inner.is_empty()
            && !inner.contains('\n')
            && !inner.contains('[')
            && !inner.contains(']')
        {
            let (target_raw, display_raw) = match inner.split_once('|') {
                Some((t, d)) => (t, d),
                None => (inner, inner),
            };
            let target = target_raw.trim();
            if !target.is_empty() {
                let display = if display_raw.trim().is_empty() {
                    target
                } else {
                    display_raw.trim()
                };
                spans.push(WikiSpan {
                    start,
                    end,
                    target: target.to_string(),
                    display: display.to_string(),
                });
                i = end;
                continue;
            }
        }
        // 这次没认出合法 wiki：从 `[[` 之后继续找，避免死在原地
        i = after;
    }
    spans
}

/// `[[名称]]` 到章节下标的解析表。键 = 章节标题 或 源文件名去扩展名（都去空白、去 `.md`）。
#[derive(Clone, Debug, Default)]
pub(crate) struct WikiTable {
    /// `Some(i)` 唯一命中第 i 章；`None` 同名命中多章（歧义）
    names: HashMap<String, Option<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WikiLookup {
    Unique(usize),
    Ambiguous,
    Missing,
}

impl WikiTable {
    pub(crate) fn new(chapters: &[Chapter]) -> Self {
        let mut t = WikiTable::default();
        for (i, ch) in chapters.iter().enumerate() {
            if let Some(stem) = ch.stem() {
                t.insert_key(&stem, i);
            }
            t.insert_key(&ch.title, i);
        }
        t
    }

    fn insert_key(&mut self, raw: &str, idx: usize) {
        let key = normalize_wiki_key(raw);
        if key.is_empty() {
            return;
        }
        match self.names.get(&key) {
            None => {
                self.names.insert(key, Some(idx));
            }
            // 同一章用标题和文件名各登记一次不算歧义；不同章撞名才算
            Some(Some(existing)) if *existing != idx => {
                self.names.insert(key, None);
            }
            _ => {}
        }
    }

    pub(crate) fn lookup(&self, target: &str) -> WikiLookup {
        let key = normalize_wiki_key(target);
        match self.names.get(&key) {
            Some(Some(i)) => WikiLookup::Unique(*i),
            Some(None) => WikiLookup::Ambiguous,
            None => WikiLookup::Missing,
        }
    }
}

fn normalize_wiki_key(raw: &str) -> String {
    let s = raw.trim();
    let s = s.split('#').next().unwrap_or(s).trim();
    let s = s.strip_suffix(".md").unwrap_or(s);
    s.trim().to_string()
}

// ---------------------------------------------------------------------------
// 图片解析与打包映射
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(crate) struct BundledAsset {
    /// 包内文件名（不含目录），已安全化并避免重名
    pub asset: String,
    pub bytes: Vec<u8>,
    pub mime: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct BundledImages {
    pub assets: Vec<BundledAsset>,
    /// markdown 里出现的图片 URL（原样）→ `assets` 下标
    pub by_url: HashMap<String, usize>,
}

impl BundledImages {
    /// 按 markdown 里写的 URL 查打包资源（导出渲染直接用它把 src 换成包内路径）
    pub(crate) fn asset_of(&self, url: &str) -> Option<&BundledAsset> {
        self.by_url
            .get(url)
            .and_then(|i| self.assets.get(*i))
    }
}

/// 一张图片在正文里的引用来源：块级图片在 `text`，行内图片在 `images`。
pub(crate) fn document_image_urls(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    for b in &doc.blocks {
        if matches!(b.kind, BlockKind::Image) {
            let url = b.text.trim();
            if !url.is_empty() {
                out.push(url.to_string());
            }
        }
        for img in &b.images {
            let url = img.url.trim();
            if !url.is_empty() {
                out.push(url.to_string());
            }
        }
    }
    out
}

/// 收集整本书（含封面）引用到的图片 URL，保持首次出现顺序。
pub(crate) fn referenced_image_urls(book: &Book) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |url: &str| {
        let url = url.trim();
        if !url.is_empty() && seen.insert(url.to_string()) {
            out.push(url.to_string());
        }
    };
    for ch in &book.chapters {
        for url in document_image_urls(&ch.doc) {
            push(&url);
        }
    }
    if let Some(cover) = book.cover_url() {
        push(cover);
    }
    out
}

/// URL 归一化：统一斜杠、去 `.`/空段、消 `..`、去 `?query`/`#frag`。
pub(crate) fn normalize_url(raw: &str) -> String {
    let s = raw.trim().replace('\\', "/");
    let s = s.split('#').next().unwrap_or(&s);
    let s = s.split('?').next().unwrap_or(s);
    let mut parts: Vec<&str> = Vec::new();
    for seg in s.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            x => parts.push(x),
        }
    }
    parts.join("/")
}

pub(crate) fn url_basename(raw: &str) -> String {
    let s = raw.trim().replace('\\', "/");
    let s = s.split('#').next().unwrap_or(&s);
    let s = s.split('?').next().unwrap_or(s);
    s.rsplit('/')
        .find(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
        .unwrap_or("")
        .to_string()
}

pub(crate) fn mime_for(name: &str) -> &'static str {
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => "application/octet-stream",
    }
}

pub(crate) fn ext_for(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => ext.to_ascii_lowercase(),
        _ => "bin".to_string(),
    }
}

/// 把 `Book.images` 里被引用到的图片解析成打包资源。
///
/// 匹配顺序：URL 原样 → 归一化路径 → 唯一文件名（"同名取最近"由 app 层解析好传进来，
/// 这里只做导出侧的容错匹配）。未命中的 URL 不进表，由调用方按格式降级并保留检查告警。
pub(crate) fn bundle_images(book: &Book) -> BundledImages {
    #[derive(Default)]
    struct Lookup {
        exact: HashMap<String, Option<usize>>,
        norm: HashMap<String, Option<usize>>,
        base: HashMap<String, Option<usize>>,
    }
    fn mark(map: &mut HashMap<String, Option<usize>>, key: String, idx: usize) {
        if key.is_empty() {
            return;
        }
        match map.get(&key) {
            None => {
                map.insert(key, Some(idx));
            }
            Some(Some(existing)) if *existing != idx => {
                map.insert(key, None);
            }
            _ => {}
        }
    }
    let mut lk = Lookup::default();
    for (i, img) in book.images.iter().enumerate() {
        mark(&mut lk.exact, img.url.trim().to_string(), i);
        mark(&mut lk.norm, normalize_url(&img.url), i);
        mark(&mut lk.base, url_basename(&img.url), i);
    }

    let mut out = BundledImages::default();
    let mut used: HashSet<String> = HashSet::new();
    let mut image_to_asset: HashMap<usize, usize> = HashMap::new();

    for url in referenced_image_urls(book) {
        let exact = lk.exact.get(&url).copied().flatten();
        let norm_key = normalize_url(&url);
        let base_key = url_basename(&url);
        let found = exact
            .or_else(|| lk.norm.get(&norm_key).copied().flatten())
            .or_else(|| lk.base.get(&base_key).copied().flatten());
        let Some(img_idx) = found else { continue };
        if let Some(asset_idx) = image_to_asset.get(&img_idx) {
            out.by_url.insert(url, *asset_idx);
            continue;
        }
        let img = &book.images[img_idx];
        let candidate = url_basename(&url);
        let candidate = if candidate.is_empty() {
            url_basename(&img.url)
        } else {
            candidate
        };
        let asset = unique_asset_name(&candidate, &mut used);
        let mime = mime_for(&asset).to_string();
        out.assets.push(BundledAsset {
            asset: asset.clone(),
            bytes: img.bytes.clone(),
            mime,
        });
        let asset_idx = out.assets.len() - 1;
        image_to_asset.insert(img_idx, asset_idx);
        out.by_url.insert(url, asset_idx);
    }
    out
}

fn unique_asset_name(raw_name: &str, used: &mut HashSet<String>) -> String {
    let raw_name = if raw_name.trim().is_empty() {
        "image"
    } else {
        raw_name.trim()
    };
    let mut base = String::new();
    for c in raw_name.chars() {
        if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' {
            base.push(c);
        } else {
            base.push('_');
        }
    }
    let base = base.trim_matches(|c: char| c == '.').to_string();
    let base = if base.is_empty() {
        "image".to_string()
    } else {
        base
    };
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s.to_string(), Some(e.to_string())),
        _ => (base.clone(), None),
    };
    let mut name = base.clone();
    let mut n = 2usize;
    while used.contains(&name) {
        name = match &ext {
            Some(e) => format!("{stem}-{n}.{e}"),
            None => format!("{stem}-{n}"),
        };
        n += 1;
    }
    used.insert(name.clone());
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wiki_spans_basic_and_alias() {
        let s = "见 [[01-序章]] 与 [[第二章|第二回]]。";
        let spans = wiki_spans(s);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].target, "01-序章");
        assert_eq!(spans[0].display, "01-序章");
        assert_eq!(&s[spans[0].start..spans[0].end], "[[01-序章]]");
        assert_eq!(spans[1].target, "第二章");
        assert_eq!(spans[1].display, "第二回");
    }

    #[test]
    fn wiki_spans_ignores_broken_forms() {
        assert!(wiki_spans("[[]]").is_empty());
        assert!(wiki_spans("[[a\nb]]").is_empty());
        assert!(wiki_spans("[[a").is_empty());
        assert!(wiki_spans("普通 [链接](url) 不动").is_empty());
        // 坏的后面跟着好的还能认出来
        let spans = wiki_spans("[[a[b]] [[ok]]");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].target, "ok");
    }

    #[test]
    fn wiki_table_unique_ambiguous_missing() {
        let chapters = vec![
            Chapter::from_markdown("第一章 山雾", "01-山雾.md", "# 第一章 山雾\n\n正文"),
            Chapter::from_markdown("第二章 旧桥", "02-旧桥.md", "# 第二章 旧桥\n\n正文"),
        ];
        let t = WikiTable::new(&chapters);
        assert_eq!(t.lookup("01-山雾"), WikiLookup::Unique(0));
        assert_eq!(t.lookup("第一章 山雾"), WikiLookup::Unique(0));
        assert_eq!(t.lookup("02-旧桥.md"), WikiLookup::Unique(1));
        assert_eq!(t.lookup("不存在"), WikiLookup::Missing);

        // 两章同名 → 歧义
        let dup = vec![
            Chapter::from_markdown("序", "a.md", "x"),
            Chapter::from_markdown("序", "b.md", "y"),
        ];
        let t2 = WikiTable::new(&dup);
        assert_eq!(t2.lookup("序"), WikiLookup::Ambiguous);
        assert_eq!(t2.lookup("a"), WikiLookup::Unique(0));
    }

    #[test]
    fn image_bundle_maps_url_variants_and_dedupes() {
        let mut book = Book::new("t");
        book.push_chapter(
            "一",
            "ch1.md",
            "![a](./images/a.png)\n\n![b](images/a.png)\n\n![c](https://x/y.png)\n",
        );
        book.push_image("./images/a.png", b"AAA".to_vec());
        book.push_image("https://x/y.png", b"YYY".to_vec());
        let bundled = bundle_images(&book);
        assert_eq!(bundled.assets.len(), 2);
        // 两种写法的同一张图映射到同一资源
        let a1 = bundled.by_url.get("./images/a.png").copied().unwrap();
        let a2 = bundled.by_url.get("images/a.png").copied().unwrap();
        assert_eq!(a1, a2);
        assert_eq!(bundled.assets[a1].bytes, b"AAA");
        assert_eq!(bundled.assets[a1].asset, "a.png");
        let c = bundled.by_url.get("https://x/y.png").copied().unwrap();
        assert_eq!(bundled.assets[c].bytes, b"YYY");
        assert_eq!(bundled.assets[c].asset, "y.png");
    }

    #[test]
    fn asset_names_avoid_collision() {
        let mut used = HashSet::new();
        assert_eq!(unique_asset_name("图 1.png", &mut used), "图_1.png");
        assert_eq!(unique_asset_name("图 1.png", &mut used), "图_1-2.png");
        assert_eq!(unique_asset_name("..", &mut used), "image");
        assert_eq!(unique_asset_name("", &mut used), "image-2");
    }
}
