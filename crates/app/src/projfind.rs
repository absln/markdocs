//! 项目级查找替换的面板状态（跨文件）。
//!
//! 数据在 `markdocs-core::project_replace`（扫盘、算计划、备份写盘），这一层只管
//! 「面板开着时键盘给谁、勾没勾、当前停在哪一行」。渲染在 `render.rs`。
//!
//! 入口是查找面板上的作用范围开关：`当前文档` ↔ `整个项目`。同一个面板同一套输入，
//! 换的只是「命中从哪来」——单篇走 `Editor::find_all`，整个项目走磁盘扫描。

use std::path::{Path, PathBuf};

use markdocs_core::project_replace::{self, Options, Plan};

/// 面板一次显示几行（文件行 + 命中行合计）
pub const PROJ_ROWS: usize = 9;

/// 面板里的一行
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// 文件行：点它 = 整个文件全勾/全不勾
    File {
        file: usize,
        /// 文件名
        name: String,
        /// 相对项目根的目录
        dir: String,
        count: usize,
        picked: usize,
    },
    /// 命中行：点它 = 这一处勾/不勾
    Hit {
        file: usize,
        hit: usize,
        line: usize,
        preview: String,
        on: bool,
    },
}

/// 面板状态
pub struct ProjFind {
    /// 作用范围切到「整个项目」了没
    pub project: bool,
    /// 围栏代码块里也替换（默认**替换**：用户明确要求代码块一起换）
    pub include_code: bool,
    /// 区分大小写
    pub case_sensitive: bool,
    /// 上一次扫描的计划
    pub plan: Option<Plan>,
    /// 当前选中行在扁平列表里的下标
    pub cur: usize,
    /// 视口从第几行开始（跟着 `cur` 走）
    scroll: usize,
    /// 上次执行结果（面板底部那行灰字）
    pub last: Option<String>,
    /// 上一次真正写过的文件（app 层拿它决定要重载哪些标签）
    pub written: Vec<PathBuf>,
}

impl Default for ProjFind {
    fn default() -> Self {
        Self {
            project: false,
            // 代码块里的内容同样算正文：跨文件批量改配置/示例时不该被悄悄跳过
            include_code: true,
            case_sensitive: false,
            plan: None,
            cur: 0,
            scroll: 0,
            last: None,
            written: Vec::new(),
        }
    }
}

impl ProjFind {
    /// 展开「整个项目」这一档时调一次：清旧结果，等第一次输入
    pub fn enter_project(&mut self) {
        self.project = true;
        self.plan = None;
        self.cur = 0;
        self.scroll = 0;
        self.last = None;
    }

    /// 缩回「当前文档」
    pub fn leave_project(&mut self) {
        self.project = false;
        self.plan = None;
        self.cur = 0;
        self.scroll = 0;
        self.last = None;
    }

    pub fn close(&mut self) {
        self.project = false;
        self.plan = None;
        self.cur = 0;
        self.scroll = 0;
        self.last = None;
        self.written.clear();
    }

    fn opts(&self) -> Options {
        Options {
            case_sensitive: self.case_sensitive,
            include_code: self.include_code,
        }
    }

    /// 重扫一遍（查询串变了就调它）。空查询直接清空，不扫盘。
    pub fn recompute(&mut self, root: &Path, query: &str) {
        if query.is_empty() {
            self.plan = None;
            self.cur = 0;
            self.scroll = 0;
            return;
        }
        self.plan = Some(project_replace::plan(root, query, &self.opts()));
        self.cur = 0;
        self.scroll = 0;
    }

    /// 扁平列表：(文件下标, `Some(命中下标)` 是命中行，`None` 是文件行)
    pub fn flat(&self) -> Vec<(usize, Option<usize>)> {
        let Some(plan) = &self.plan else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (fi, f) in plan.files.iter().enumerate() {
            out.push((fi, None));
            for hi in 0..f.hits.len() {
                out.push((fi, Some(hi)));
            }
        }
        out
    }

    /// 视口内的行（给渲染用）
    pub fn rows(&self) -> Vec<Row> {
        let Some(plan) = &self.plan else {
            return Vec::new();
        };
        let flat = self.flat();
        let start = self.scroll.min(flat.len().saturating_sub(1));
        flat.iter()
            .skip(start)
            .take(PROJ_ROWS)
            .filter_map(|(fi, hi)| {
                let f = plan.files.get(*fi)?;
                match hi {
                    None => Some(Row::File {
                        file: *fi,
                        name: f
                            .path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        dir: f
                            .path
                            .parent()
                            .map(|d| plan.rel(d).display().to_string().replace('\\', "/"))
                            .unwrap_or_default(),
                        count: f.hits.len(),
                        picked: f.picked(),
                    }),
                    Some(hi) => {
                        let h = f.hits.get(*hi)?;
                        Some(Row::Hit {
                            file: *fi,
                            hit: *hi,
                            line: h.line,
                            preview: h.preview.clone(),
                            on: h.on,
                        })
                    }
                }
            })
            .collect()
    }

    /// 面板底部那行统计
    pub fn summary(&self) -> String {
        let Some(plan) = &self.plan else {
            return String::new();
        };
        if plan.files.is_empty() {
            return if plan.skipped.is_empty() {
                "没有命中".to_string()
            } else {
                format!("没有命中（{} 篇读不了）", plan.skipped.len())
            };
        }
        format!(
            "{} 篇 · {} 处 · 已勾 {} 处",
            plan.files.len(),
            plan.total(),
            plan.picked()
        )
    }

    pub fn picked(&self) -> usize {
        self.plan.as_ref().map(|p| p.picked()).unwrap_or(0)
    }

    pub fn picked_files(&self) -> usize {
        self.plan.as_ref().map(|p| p.picked_files()).unwrap_or(0)
    }

    pub fn move_by(&mut self, delta: isize) {
        let n = self.flat().len();
        if n == 0 {
            self.cur = 0;
            self.scroll = 0;
            return;
        }
        let mut c = self.cur as isize + delta;
        if c < 0 {
            c = 0;
        }
        if c as usize >= n {
            c = n as isize - 1;
        }
        self.cur = c as usize;
        // 让选中行始终在视口里
        if self.cur < self.scroll {
            self.scroll = self.cur;
        } else if self.cur >= self.scroll + PROJ_ROWS {
            self.scroll = self.cur + 1 - PROJ_ROWS;
        }
    }

    /// 空格 / 回车：切换当前行的勾选
    pub fn toggle_cur(&mut self) {
        let Some((fi, hi)) = self.flat().get(self.cur).copied() else {
            return;
        };
        self.toggle(fi, hi);
    }

    /// 鼠标点第 `index` 行（全局扁平下标）：先选中它，再切勾选
    pub fn click(&mut self, index: usize) {
        let n = self.flat().len();
        if n == 0 {
            return;
        }
        self.cur = index.min(n - 1);
        self.toggle_cur();
    }

    /// 视口起始下标（渲染时算全局行号用）
    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// 点某一行：`hi = None` 是文件行（整文件全勾/全不勾）
    pub fn toggle(&mut self, fi: usize, hi: Option<usize>) {
        let Some(plan) = self.plan.as_mut() else {
            return;
        };
        let Some(f) = plan.files.get_mut(fi) else {
            return;
        };
        match hi {
            None => {
                let all_on = f.hits.iter().all(|h| h.on);
                f.set_all(!all_on);
            }
            Some(hi) => {
                if let Some(h) = f.hits.get_mut(hi) {
                    h.on = !h.on;
                }
            }
        }
    }

    /// 把计划交给写盘，返回结果串；写完顺手重扫一遍（结果会缩）
    pub fn apply(&mut self, with: &str, backup: &Path, root: &Path, query: &str) -> String {
        let Some(plan) = self.plan.clone() else {
            return "没有可替换的内容".to_string();
        };
        if plan.picked() == 0 {
            return "没有勾选任何命中".to_string();
        }
        let report = project_replace::apply(&plan, with, backup);
        let n = report.count();
        let files = report.written.len();
        self.written = report.written.iter().map(|(p, _)| p.clone()).collect();
        let msg = if report.skipped.is_empty() {
            format!(
                "已替换 {files} 篇 · {n} 处（原文备份在 {})",
                backup.display()
            )
        } else {
            format!(
                "已替换 {files} 篇 · {n} 处 · {} 篇跳过：{}",
                report.skipped.len(),
                report
                    .skipped
                    .iter()
                    .map(|(p, r)| format!(
                        "{}（{r}）",
                        p.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default()
                    ))
                    .collect::<Vec<_>>()
                    .join("，")
            )
        };
        // 计划里的原文已经过期，重扫一次
        self.recompute(root, query);
        self.last = Some(msg.clone());
        msg
    }
}

/// 备份目录：`%APPDATA%\MarkDocs\backup\<时间戳>`（取不到 APPDATA 就落临时目录）
pub fn backup_dir() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    base.join("MarkDocs").join("backup").join(stamp.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdocs_core::project_replace::{FileHit, HitRow};

    /// 只造一处命中
    fn hit_row(line: usize, start: usize, end: usize, preview: &str) -> HitRow {
        HitRow {
            line,
            start,
            end,
            preview: preview.to_string(),
            on: true,
        }
    }

    fn tmpdir(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("markdocs-projfind-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn p_with(files: Vec<(PathBuf, Vec<HitRow>)>) -> ProjFind {
        let mut p = ProjFind::default();
        let mut plan = Plan::default();
        for (path, hits) in files {
            plan.files.push(FileHit {
                path,
                src: String::new(),
                before: 0,
                hits,
            });
        }
        p.plan = Some(plan);
        p
    }

    #[test]
    fn rows_interleave_files_and_hits() {
        let p = p_with(vec![
            (
                PathBuf::from("D:/p/a.md"),
                vec![hit_row(3, 0, 2, "甲"), hit_row(7, 0, 2, "乙")],
            ),
            (PathBuf::from("D:/p/b.md"), vec![hit_row(1, 0, 2, "丙")]),
        ]);
        let rows = p.rows();
        assert_eq!(rows.len(), 5, "2 个文件行 + 3 个命中行");
        assert!(matches!(rows[0], Row::File { count: 2, .. }));
        assert!(matches!(rows[1], Row::Hit { line: 3, .. }));
        assert!(matches!(rows[3], Row::File { count: 1, .. }));
        assert_eq!(p.summary(), "2 篇 · 3 处 · 已勾 3 处");
    }

    #[test]
    fn toggling_a_file_clears_its_hits_and_the_count_follows() {
        let mut p = p_with(vec![(
            PathBuf::from("D:/p/a.md"),
            vec![hit_row(1, 0, 1, "甲"), hit_row(2, 0, 1, "乙")],
        )]);
        p.toggle(0, None);
        assert_eq!(p.picked(), 0);
        assert_eq!(p.plan.as_ref().unwrap().files[0].picked(), 0);
        p.toggle(0, None);
        assert_eq!(p.picked(), 2);
        p.toggle(0, Some(1));
        assert_eq!(p.picked(), 1, "单点一处只影响那一处");
        assert_eq!(p.picked_files(), 1);
    }

    #[test]
    fn moving_selection_scrolls_the_viewport() {
        let hits: Vec<HitRow> = (0..20).map(|i| hit_row(i + 1, 0, 1, "x")).collect();
        let mut p = p_with(vec![(PathBuf::from("D:/p/a.md"), hits)]);
        assert_eq!(p.rows().len(), PROJ_ROWS);
        for _ in 0..PROJ_ROWS + 2 {
            p.move_by(1);
        }
        let first = p.rows().first().cloned().unwrap();
        // 选中行必须还看得见：视口跟着往下挪了
        assert!(
            !matches!(first, Row::File { .. }),
            "文件行已经滚出去了：{first:?}"
        );
        assert!(p.cur >= p.scroll && p.cur < p.scroll + PROJ_ROWS);
        for _ in 0..100 {
            p.move_by(1);
        }
        assert_eq!(p.cur, 20, "最后一行的下标 = 文件行 + 20 个命中行 - 1");
        p.move_by(-100);
        assert_eq!(p.cur, 0);
    }

    #[test]
    fn recompute_scans_the_project() {
        let d = tmpdir("scan");
        std::fs::write(d.join("a.md"), "alpha beta\nalpha\n").unwrap();
        std::fs::write(d.join("b.md"), "beta\n").unwrap();
        let mut p = ProjFind::default();
        p.enter_project();
        p.recompute(&d, "alpha");
        assert_eq!(p.plan.as_ref().unwrap().files.len(), 1);
        assert_eq!(p.picked(), 2);
        // 换个查询串：结果跟着换
        p.recompute(&d, "beta");
        assert_eq!(p.plan.as_ref().unwrap().files.len(), 2);
        // 空串清空
        p.recompute(&d, "");
        assert!(p.plan.is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn apply_writes_files_and_reports() {
        let d = tmpdir("apply");
        // 备份目录在项目外（真实实现也是放 %APPDATA%），否则备份副本会被当成正文再扫一遍
        let back = tmpdir("apply-backup");
        std::fs::write(d.join("a.md"), "旧 alpha\n").unwrap();
        let mut p = ProjFind::default();
        p.enter_project();
        p.recompute(&d, "alpha");
        let msg = p.apply("新", &back, &d, "alpha");
        assert!(msg.contains("已替换 1 篇"), "{msg}");
        assert_eq!(std::fs::read_to_string(d.join("a.md")).unwrap(), "旧 新\n");
        assert!(
            p.plan.as_ref().unwrap().files.is_empty(),
            "写完重扫应该没命中了"
        );
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&back);
    }
}
