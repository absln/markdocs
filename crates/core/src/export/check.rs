//! 导出前只读检查：把断链、缺图、同名歧义、空章节列成清单，**只报告不自动修**。
//!
//! 与各导出格式的 manifest/spine 组装共用同一套 `Book` / `WikiTable` / `BundledImages`，
//! 所以检查结果和实际打包不会出现"检查说没问题、导出却缺条目"的口径漂移。

use std::collections::HashSet;

use super::book::{BundledImages, WikiLookup, WikiTable, bundle_images, wiki_spans};
use super::{Book, Chapter};
use crate::model::BlockKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IssueKind {
    EmptyBook,
    EmptyChapter,
    MissingImage,
    BrokenWiki,
    AmbiguousWiki,
    /// EPUB 出包自检（结构 / 清单 / 站内引用 / XHTML 良构）没过的项
    EpubRule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub kind: IssueKind,
    /// 章节下标（封面等全局问题为 None）
    pub chapter: Option<usize>,
    /// 图片 URL / wiki 目标名 / 章节标题
    pub target: String,
}

impl Issue {
    pub fn message(&self) -> String {
        match self.kind {
            IssueKind::EmptyBook => "空书：还没有任何章节".to_string(),
            IssueKind::EmptyChapter => format!(
                "空章节：第 {} 章「{}」没有内容",
                self.chapter.unwrap_or(0) + 1,
                self.target
            ),
            IssueKind::MissingImage => match self.chapter {
                Some(i) => format!("第 {} 章缺图：{}", i + 1, self.target),
                None => format!("缺图：{}", self.target),
            },
            IssueKind::BrokenWiki => match self.chapter {
                Some(i) => format!("第 {} 章断链：[[{}]] 找不到对应章节", i + 1, self.target),
                None => format!("断链：[[{}]] 找不到对应章节", self.target),
            },
            IssueKind::AmbiguousWiki => match self.chapter {
                Some(i) => format!(
                    "第 {} 章重名歧义：[[{}]] 匹配到多个章节，未生成链接",
                    i + 1,
                    self.target
                ),
                None => format!("重名歧义：[[{}]] 匹配到多个章节，未生成链接", self.target),
            },
            IssueKind::EpubRule => format!("EPUB 自检：{}", self.target),
        }
    }
}

/// 扫描整本书，按出现顺序返回去重后的问题清单。
pub fn check_book(book: &Book) -> Vec<Issue> {
    let mut issues = Vec::new();
    if book.chapters.is_empty() {
        issues.push(Issue {
            kind: IssueKind::EmptyBook,
            chapter: None,
            target: String::new(),
        });
    }
    let images = bundle_images(book);
    let wiki = WikiTable::new(&book.chapters);

    if let Some(cover) = book.cover_url() {
        if images.asset_of(cover).is_none() {
            issues.push(Issue {
                kind: IssueKind::MissingImage,
                chapter: None,
                target: cover.to_string(),
            });
        }
    }

    for (ci, ch) in book.chapters.iter().enumerate() {
        if is_empty_chapter(ch) {
            issues.push(Issue {
                kind: IssueKind::EmptyChapter,
                chapter: Some(ci),
                target: ch.title.clone(),
            });
        }
        for b in &ch.doc.blocks {
            if matches!(b.kind, BlockKind::Image) {
                check_image(&images, b.text.trim(), ci, &mut issues);
            }
            for img in &b.images {
                check_image(&images, img.url.trim(), ci, &mut issues);
            }
            if matches!(b.kind, BlockKind::CodeFence(_)) {
                continue;
            }
            // 双链在模型里已有结构化表示（`LinkKind::Wiki`），不再从渲染文本里扫 `[[ ]]`。
            // 兼容仍有 `[[ ]]` 字面文本的老数据（例如未编辑过的块的 `source` 未参与解析）。
            let mut targets: Vec<String> = b
                .links
                .iter()
                .filter(|l| matches!(l.kind, crate::model::LinkKind::Wiki))
                .map(|l| l.href.clone())
                .collect();
            for sp in wiki_spans(&b.text) {
                // 行内代码里的 `[[x]]` 只是代码示例，不当作链接检查
                if !b.style_at(sp.start).code && !targets.contains(&sp.target) {
                    targets.push(sp.target);
                }
            }
            for target in targets {
                match wiki.lookup(&target) {
                    WikiLookup::Unique(_) => {}
                    WikiLookup::Missing => issues.push(Issue {
                        kind: IssueKind::BrokenWiki,
                        chapter: Some(ci),
                        target,
                    }),
                    WikiLookup::Ambiguous => issues.push(Issue {
                        kind: IssueKind::AmbiguousWiki,
                        chapter: Some(ci),
                        target,
                    }),
                }
            }
        }
    }

    let mut seen = HashSet::new();
    issues.retain(|i| seen.insert((i.kind, i.chapter, i.target.clone())));
    issues
}

fn check_image(images: &BundledImages, url: &str, ci: usize, issues: &mut Vec<Issue>) {
    if url.is_empty() {
        return;
    }
    if images.asset_of(url).is_none() {
        issues.push(Issue {
            kind: IssueKind::MissingImage,
            chapter: Some(ci),
            target: url.to_string(),
        });
    }
}

fn is_empty_chapter(ch: &Chapter) -> bool {
    !ch.doc.blocks.iter().any(|b| match b.kind {
        BlockKind::Image | BlockKind::Table | BlockKind::Math | BlockKind::ThematicBreak => true,
        BlockKind::LinkDef => false,
        _ => !b.text.trim().is_empty(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_book_reports() {
        let book = Book::new("空书");
        let issues = check_book(&book);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].kind, IssueKind::EmptyBook);
        assert!(issues[0].message().contains("空书"));
    }

    #[test]
    fn empty_chapter_reports() {
        let mut book = Book::new("t");
        book.chapters
            .push(Chapter::new("空章", "01.md", crate::model::Document::new()));
        let issues = check_book(&book);
        let kinds: Vec<_> = issues.iter().map(|i| i.kind).collect();
        assert!(kinds.contains(&IssueKind::EmptyChapter), "{issues:?}");
        assert!(
            issues
                .iter()
                .any(|i| i.kind == IssueKind::EmptyChapter && i.message().contains("第 1 章"))
        );
    }

    #[test]
    fn missing_image_and_wiki_are_listed_not_fixed() {
        let mut book = Book::new("t");
        book.push_chapter(
            "第一章",
            "01-山雾.md",
            "![图](./images/缺.png)\n\n见 [[第二章]] 和 [[不存在]]。\n",
        );
        book.push_chapter("第二章", "02-旧桥.md", "# 第二章\n\n正文");
        let issues = check_book(&book);
        assert!(
            issues
                .iter()
                .any(|i| i.kind == IssueKind::MissingImage && i.target == "./images/缺.png")
        );
        assert!(
            issues
                .iter()
                .any(|i| i.kind == IssueKind::BrokenWiki && i.target == "不存在")
        );
        // 能解析到的 wiki 不报
        assert!(
            !issues
                .iter()
                .any(|i| i.kind == IssueKind::BrokenWiki && i.target == "第二章")
        );
    }

    #[test]
    fn ambiguous_wiki_reports() {
        let mut book = Book::new("t");
        book.push_chapter("序", "a.md", "[[序]]\n");
        book.push_chapter("序", "b.md", "正文");
        let issues = check_book(&book);
        assert!(
            issues
                .iter()
                .any(|i| i.kind == IssueKind::AmbiguousWiki && i.target == "序")
        );
    }

    #[test]
    fn wiki_inside_code_is_ignored() {
        let mut book = Book::new("t");
        book.push_chapter(
            "一",
            "01.md",
            "行内 `[[不存在]]` 示例\n\n```\n[[也不存在]]\n```\n",
        );
        let issues = check_book(&book);
        assert!(
            !issues.iter().any(|i| i.kind == IssueKind::BrokenWiki),
            "{issues:?}"
        );
    }

    #[test]
    fn known_image_and_cover_do_not_warn() {
        let mut book = Book::new("t").with_meta("封面", "./images/cover.png");
        book.push_chapter("一", "01.md", "![插图](./images/a.png)\n");
        book.push_image("./images/a.png", b"A".to_vec());
        book.push_image("./images/cover.png", b"C".to_vec());
        let issues = check_book(&book);
        assert!(issues.is_empty(), "{issues:?}");
    }
}
