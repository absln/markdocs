//! 项目级查找替换：跨文件逐行匹配 → 预览勾选 → 备份 → 批量写盘。
//!
//! 这一层只管两件事：算出「哪些文件、哪一行、哪一段」要改，以及怎么安全写回去。
//! 不碰 UI，也不读输入。
//!
//! 三条规矩：
//!
//! 1. **默认不动围栏代码块**（``` / ~~~ 里是示例代码，批量替换进去通常不是本意），
//!    需要时由调用方把 `include_code` 打开。
//! 2. **写盘前校验原文哈希**（[`index::fnv1a`]）——文件在面板开着的时候被外部改过，
//!    就跳过并报原因，绝不静默覆盖别人的改动。
//! 3. **先备份再写**：每个要改的文件原样复制到备份目录，写完后用户随时能捞回来。

use std::path::{Path, PathBuf};

/// 单次扫描最多收多少个文件（防止在超大仓库里把面板卡住）
pub const MAX_FILES: usize = 3000;
/// 递归深度上限
const MAX_DEPTH: usize = 8;
/// 预览行最多留多少字（按字符，不是字节）
const PREVIEW_CHARS: usize = 120;

/// 匹配选项
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// 区分大小写。默认不区分，和 `Editor::find_all` 同一口径
    pub case_sensitive: bool,
    /// 围栏代码块里的内容要不要替换
    pub include_code: bool,
}

/// 一处命中
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitRow {
    /// 行号，1 起（给人看）
    pub line: usize,
    /// 文件内字节偏移
    pub start: usize,
    pub end: usize,
    /// 该行原文（压掉首尾空白，超长截断）
    pub preview: String,
    /// 面板里勾没勾（默认全勾）
    pub on: bool,
}

/// 一个文件命中多少处
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    pub path: PathBuf,
    /// 扫描时读到的原文：写盘前用它算哈希确认磁盘上还是这一份
    pub src: String,
    /// `fnv1a(src)`
    pub before: u64,
    pub hits: Vec<HitRow>,
}

impl FileHit {
    /// 这个文件里勾了几处
    pub fn picked(&self) -> usize {
        self.hits.iter().filter(|h| h.on).count()
    }

    /// 整个文件勾上/取消
    pub fn set_all(&mut self, on: bool) {
        for h in &mut self.hits {
            h.on = on;
        }
    }
}

/// 一次项目替换的完整计划
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// 扫描的项目根（备份目录要按它算相对路径）
    pub root: PathBuf,
    pub files: Vec<FileHit>,
    /// 读了但没能扫的文件及原因（不静默跳过）
    pub skipped: Vec<(PathBuf, String)>,
}

impl Plan {
    /// 一共命中多少处
    pub fn total(&self) -> usize {
        self.files.iter().map(|f| f.hits.len()).sum()
    }

    /// 勾上了多少处
    pub fn picked(&self) -> usize {
        self.files.iter().map(|f| f.picked()).sum()
    }

    /// 勾上了的文件数
    pub fn picked_files(&self) -> usize {
        self.files.iter().filter(|f| f.picked() > 0).count()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// 某文件相对项目根的路径（备份目录里照这个结构摆）
    pub fn rel(&self, path: &Path) -> PathBuf {
        path.strip_prefix(&self.root).unwrap_or(path).to_path_buf()
    }
}

/// 写盘结果
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplyReport {
    /// 写成功的文件 → 改了几处
    pub written: Vec<(PathBuf, usize)>,
    /// 没写的文件及原因（外部改过 / 读写失败）
    pub skipped: Vec<(PathBuf, String)>,
    /// 备份目录（有文件要改时才建）
    pub backup: Option<PathBuf>,
}

impl ApplyReport {
    pub fn count(&self) -> usize {
        self.written.iter().map(|(_, n)| *n).sum()
    }
}

/// 扫描项目根下所有 `.md` / `.markdown`，返回计划。
///
/// 按路径排序，同样的输入两次扫出来的顺序一致（面板列表不会跳）。
pub fn plan(root: &Path, query: &str, opts: &Options) -> Plan {
    let mut plan = Plan {
        root: root.to_path_buf(),
        ..Plan::default()
    };
    if query.is_empty() {
        return plan;
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    walk(root, 0, &mut paths);
    paths.sort();
    for p in paths {
        let src = match std::fs::read_to_string(&p) {
            Ok(s) => s,
            Err(e) => {
                plan.skipped.push((p, format!("读取失败：{e}")));
                continue;
            }
        };
        let hits = scan_text(&src, query, opts);
        if hits.is_empty() {
            continue;
        }
        plan.files.push(FileHit {
            before: crate::index::fnv1a(src.as_bytes()),
            path: p,
            src,
            hits,
        });
    }
    plan
}

/// 在 `src` 里逐行找 `query`。围栏代码块（``` / ~~~）默认跳过。
///
/// 逐行匹配意味着跨行的查询串匹配不到——替换就是按行改的，跨行本来也没法预览。
pub fn scan_text(src: &str, query: &str, opts: &Options) -> Vec<HitRow> {
    let mut out = Vec::new();
    if query.is_empty() {
        return out;
    }
    let q = if opts.case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };
    let mut offset = 0usize;
    let mut fence: Option<&'static str> = None;
    for (i, line) in src.split_inclusive('\n').enumerate() {
        let lineno = i + 1;
        let line_start = offset;
        offset += line.len();
        let body = line.trim_end_matches(['\r', '\n']);
        let trimmed = body.trim_start();
        // 围栏开合行本身不参与匹配
        let marker: Option<&'static str> = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        if let Some(m) = marker {
            fence = if fence == Some(m) { None } else { Some(m) };
            continue;
        }
        if fence.is_some() && !opts.include_code {
            continue;
        }
        let hay = if opts.case_sensitive {
            body.to_string()
        } else {
            body.to_lowercase()
        };
        // 小写化后字节长度偶尔会变，定位到的位置要回原文校验边界（同 `find_all`）
        let mut from = 0usize;
        while from + q.len() <= hay.len() {
            let Some(p) = hay[from..].find(&q) else {
                break;
            };
            let s = from + p;
            let e = s + q.len();
            if body.is_char_boundary(s) && body.is_char_boundary(e) {
                out.push(HitRow {
                    line: lineno,
                    start: line_start + s,
                    end: line_start + e,
                    preview: preview_of(body),
                    on: true,
                });
            }
            from = s + hay[s..].chars().next().map_or(1, |c| c.len_utf8());
        }
    }
    out
}

fn preview_of(body: &str) -> String {
    let t = body.trim();
    if t.chars().count() <= PREVIEW_CHARS {
        return t.to_string();
    }
    let mut s: String = t.chars().take(PREVIEW_CHARS).collect();
    s.push('…');
    s
}

/// 按勾选情况算出新内容，返回 `(新文本, 改了几处)`。
pub fn rewrite(file: &FileHit, with: &str) -> (String, usize) {
    let mut picked: Vec<&HitRow> = file.hits.iter().filter(|h| h.on).collect();
    if picked.is_empty() {
        return (file.src.clone(), 0);
    }
    // 自后向前换：前面的偏移不会失效
    picked.sort_by_key(|h| h.start);
    let mut out = file.src.clone();
    let mut n = 0;
    for h in picked.iter().rev() {
        if h.start > h.end || !out.is_char_boundary(h.start) || !out.is_char_boundary(h.end) {
            continue;
        }
        out.replace_range(h.start..h.end, with);
        n += 1;
    }
    (out, n)
}

/// 落盘：先备份、后写。中途失败就停下并报出哪个文件，已完成的不回滚（有备份兜底）。
pub fn apply(plan: &Plan, with: &str, backup_dir: &Path) -> ApplyReport {
    let mut report = ApplyReport::default();
    for file in &plan.files {
        if file.picked() == 0 {
            continue;
        }
        let cur = match std::fs::read_to_string(&file.path) {
            Ok(s) => s,
            Err(e) => {
                report
                    .skipped
                    .push((file.path.clone(), format!("读取失败：{e}")));
                continue;
            }
        };
        if crate::index::fnv1a(cur.as_bytes()) != file.before {
            report.skipped.push((
                file.path.clone(),
                "面板打开后这个文件被外部改过，已跳过（重新查找一次再替换）".to_string(),
            ));
            continue;
        }
        let (new, n) = rewrite(file, with);
        if n == 0 {
            continue;
        }
        // 备份要先成功：备份写不进去就不动原文件
        let back = backup_dir.join(plan.rel(&file.path));
        if let Some(dir) = back.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                report
                    .skipped
                    .push((file.path.clone(), format!("备份目录建不了：{e}")));
                continue;
            }
        }
        if let Err(e) = std::fs::write(&back, &file.src) {
            report
                .skipped
                .push((file.path.clone(), format!("备份失败，未改动：{e}")));
            continue;
        }
        report.backup = Some(backup_dir.to_path_buf());
        if let Err(e) = std::fs::write(&file.path, new) {
            // 写到一半失败：尽力把原文放回去
            let _ = std::fs::write(&file.path, &file.src);
            report
                .skipped
                .push((file.path.clone(), format!("写入失败，已还原原文：{e}")));
            continue;
        }
        report.written.push((file.path.clone(), n));
    }
    report
}

/// 递归收 `.md` / `.markdown`，跳过隐藏目录与构建产物目录。
fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH || out.len() >= MAX_FILES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        if out.len() >= MAX_FILES {
            return;
        }
        let p = e.path();
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if p.is_dir() {
            if name.starts_with('.')
                || matches!(
                    name.as_str(),
                    "target" | "node_modules" | "dist" | "stage" | "vendor"
                )
            {
                continue;
            }
            walk(&p, depth + 1, out);
        } else {
            let lower = name.to_lowercase();
            if lower.ends_with(".md") || lower.ends_with(".markdown") {
                out.push(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("markdocs-projrep-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const O: Options = Options {
        case_sensitive: false,
        include_code: false,
    };

    #[test]
    fn plan_groups_hits_by_file() {
        let d = tmpdir("group");
        std::fs::write(d.join("a.md"), "# 甲\n\n这里说 Rust，那里也说 rust\n").unwrap();
        std::fs::write(d.join("b.md"), "无关内容\n").unwrap();
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub/c.md"), "rust 又一次\n").unwrap();

        let p = plan(&d, "rust", &O);
        assert_eq!(p.files.len(), 2, "只有两个文件命中");
        assert_eq!(p.total(), 3, "大小写不敏感，共三处");
        let a = p.files.iter().find(|f| f.path.ends_with("a.md")).unwrap();
        assert_eq!(a.hits.len(), 2);
        assert_eq!(a.hits[0].line, 3, "行号是 1 起");
        assert!(a.hits[0].preview.contains("Rust"), "预览带原文");
        assert_eq!(a.picked(), 2, "默认全勾");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn code_fences_are_left_alone_unless_asked() {
        let src = "正文 rust\n\n```rust\nfn main() { rust }\n```\n\n结尾 rust\n";
        let hits = scan_text(src, "rust", &O);
        assert_eq!(hits.len(), 2, "围栏里的那处不碰");
        let on = Options {
            include_code: true,
            ..O
        };
        // 围栏开合行（```rust / ```）自身不算命中
        assert_eq!(scan_text(src, "rust", &on).len(), 3);
    }

    #[test]
    fn rewrite_respects_per_hit_choices_and_keeps_crlf() {
        let src = "a rust b\r\nc rust d\r\n";
        let mut hits = scan_text(src, "rust", &O);
        assert_eq!(hits.len(), 2);
        hits[1].on = false;
        let f = FileHit {
            path: PathBuf::from("x.md"),
            src: src.to_string(),
            before: crate::index::fnv1a(src.as_bytes()),
            hits,
        };
        let (out, n) = rewrite(&f, "Go");
        assert_eq!(n, 1);
        assert_eq!(out, "a Go b\r\nc rust d\r\n", "只改勾上的，CRLF 原样保留");
    }

    #[test]
    fn apply_backs_up_then_writes() {
        let d = tmpdir("apply");
        std::fs::write(d.join("a.md"), "旧 rust 文\n").unwrap();
        let p = plan(&d, "rust", &O);
        let back = d.join("backup");
        let r = apply(&p, "新", &back);
        assert_eq!(r.count(), 1);
        assert_eq!(
            std::fs::read_to_string(d.join("a.md")).unwrap(),
            "旧 新 文\n"
        );
        let saved = std::fs::read_to_string(back.join("a.md")).unwrap();
        assert_eq!(saved, "旧 rust 文\n", "备份是改之前的原文");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn apply_skips_file_changed_after_scan() {
        let d = tmpdir("stale");
        std::fs::write(d.join("a.md"), "rust\n").unwrap();
        let p = plan(&d, "rust", &O);
        // 扫描之后外部又改了它
        std::fs::write(d.join("a.md"), "rust 被别人改过\n").unwrap();
        let r = apply(&p, "Go", &d.join("backup"));
        assert_eq!(r.count(), 0);
        assert_eq!(r.skipped.len(), 1);
        assert!(
            r.skipped[0].1.contains("外部改过"),
            "要说清原因：{}",
            r.skipped[0].1
        );
        assert_eq!(
            std::fs::read_to_string(d.join("a.md")).unwrap(),
            "rust 被别人改过\n",
            "别人的改动不能被我覆盖"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn build_dirs_and_hidden_dirs_are_not_scanned() {
        let d = tmpdir("skipdirs");
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::create_dir_all(d.join("target")).unwrap();
        std::fs::write(d.join(".git/x.md"), "rust\n").unwrap();
        std::fs::write(d.join("target/y.md"), "rust\n").unwrap();
        std::fs::write(d.join("真.md"), "rust\n").unwrap();
        let p = plan(&d, "rust", &O);
        assert_eq!(p.files.len(), 1, "只扫到真.md");
        assert!(p.files[0].path.ends_with("真.md"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
