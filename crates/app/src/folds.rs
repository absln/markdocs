//! 代码块折叠集：按文档记 `%APPDATA%\MarkDocs\folds.txt`，一行一篇 `<路径>\t<指纹>,<指纹>…`。
//!
//! 指纹取块源文本的 FNV，不记块序号——文件里别处插了段落，折叠仍能对上。

use std::path::{Path, PathBuf};

use markdocs_core::index::fnv1a;
use markdocs_core::model::BlockKind;
use markdocs_core::{Block, Editor};

fn file() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MARKDOCS_FOLDS_FILE") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))?;
    Some(base.join("MarkDocs").join("folds.txt"))
}

fn print_of(b: &Block) -> u64 {
    fnv1a(b.source.as_deref().unwrap_or(&b.text).as_bytes())
}

/// 某文档记盘上的折叠集（空 = 没有记录或读不到）。
pub(crate) fn load(doc: &Path) -> Vec<u64> {
    file().map(|f| load_from(&f, doc)).unwrap_or_default()
}

fn load_from(f: &Path, doc: &Path) -> Vec<u64> {
    let Ok(text) = std::fs::read_to_string(f) else {
        return Vec::new();
    };
    let key = doc.to_string_lossy().to_lowercase();
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(p, _)| p.trim().to_lowercase() == key)
        .map(|(_, v)| {
            v.split(',')
                .filter_map(|s| s.trim().parse::<u64>().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// 覆盖写某文档的折叠集；空集就删掉这一行（别留空记录）。
pub(crate) fn save(doc: &Path, prints: &[u64]) {
    if let Some(f) = file() {
        save_to(&f, doc, prints);
    }
}

fn save_to(f: &Path, doc: &Path, prints: &[u64]) {
    let key = doc.to_string_lossy();
    let mut kept: Vec<String> = std::fs::read_to_string(f)
        .map(|t| t.lines().map(str::to_string).collect())
        .unwrap_or_default();
    kept.retain(|l| {
        l.split_once('\t')
            .map(|(p, _)| p.trim().to_lowercase() != key.to_lowercase())
            .unwrap_or(false)
    });
    if !prints.is_empty() {
        let list: Vec<String> = prints.iter().map(u64::to_string).collect();
        kept.push(format!("{key}\t{}", list.join(",")));
    }
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(f, kept.join("\n") + "\n");
}

/// 打开文档后把记下的折叠集套回编辑器
pub(crate) fn restore(ed: &mut Editor, doc: &Path) {
    let want = load(doc);
    if want.is_empty() {
        return;
    }
    for i in 0..ed.doc.blocks.len() {
        let b = &ed.doc.blocks[i];
        if matches!(b.kind, BlockKind::CodeFence(_)) && want.contains(&print_of(b)) {
            ed.set_fold(i, true);
        }
    }
}

/// 当前折叠着的代码块 → 指纹集（写盘用）
pub(crate) fn collect(ed: &Editor) -> Vec<u64> {
    (0..ed.doc.blocks.len())
        .filter(|&i| matches!(ed.doc.blocks[i].kind, BlockKind::CodeFence(_)) && ed.is_folded(i))
        .map(|i| print_of(&ed.doc.blocks[i]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 同一份折叠集来回读写；测试直接用 `_to`/`_from` 指到临时文件，
    /// 不走 `MARKDOCS_FOLDS_FILE` 环境变量（并行跑测试会互相踩）。
    #[test]
    fn fold_set_round_trips_per_document() {
        let tmp = std::env::temp_dir().join(format!("md-folds-{}", std::process::id()));
        let _ = std::fs::remove_file(&tmp);

        let a = Path::new("C:/docs/a.md");
        let b = Path::new("C:/docs/b.md");
        save_to(&tmp, a, &[11, 22]);
        save_to(&tmp, b, &[33]);
        assert_eq!(load_from(&tmp, a), vec![11, 22]);
        assert_eq!(load_from(&tmp, b), vec![33]);

        // 空集删掉那一行，别的文档不受影响
        save_to(&tmp, a, &[]);
        assert!(load_from(&tmp, a).is_empty());
        assert_eq!(load_from(&tmp, b), vec![33]);

        // 同一文档写两次不叠加
        save_to(&tmp, b, &[44]);
        save_to(&tmp, b, &[55]);
        assert_eq!(load_from(&tmp, b), vec![55]);

        let _ = std::fs::remove_file(&tmp);
    }

    /// 折叠状态按块源文本记：文档中间插入一段后，折叠仍落在原来那个代码块上。
    #[test]
    fn fold_follows_block_content_not_position() {
        let src = "# 标题\n\n```rust\nfn a() {}\n```\n\n正文\n\n```rust\nfn b() {}\n```\n";
        let mut ed = Editor::from_markdown(src);
        let fences: Vec<usize> = (0..ed.doc.blocks.len())
            .filter(|&i| matches!(ed.doc.blocks[i].kind, BlockKind::CodeFence(_)))
            .collect();
        assert_eq!(fences.len(), 2);
        ed.set_fold(fences[1], true);
        let prints = collect(&ed);
        assert_eq!(prints.len(), 1);

        // 记盘 → 重开（正文里插了新内容，块序号整体后移）
        let tmp = std::env::temp_dir().join(format!("md-folds2-{}.txt", std::process::id()));
        let doc = Path::new("C:/docs/x.md");
        save_to(&tmp, doc, &prints);

        let mut again = Editor::from_markdown(&src.replace("正文", "正文\n\n新加的一行"));
        // restore 读的是全局文件，这里用手动口径复现同一逻辑
        for i in 0..again.doc.blocks.len() {
            let b = &again.doc.blocks[i];
            if matches!(b.kind, BlockKind::CodeFence(_)) && prints.contains(&print_of(b)) {
                again.set_fold(i, true);
            }
        }
        let folded: Vec<usize> = (0..again.doc.blocks.len())
            .filter(|&i| again.is_folded(i))
            .collect();
        assert_eq!(folded.len(), 1);
        assert!(matches!(
            again.doc.blocks[folded[0]].kind,
            BlockKind::CodeFence(_)
        ));
        assert!(again.doc.blocks[folded[0]].text.contains("fn b"));

        let _ = std::fs::remove_file(&tmp);
    }
}
