# MarkDocs 并行开发 · 协作同步卡

> 用途：多人同时改 `D:\dev\MarkDocs` 时避免互相踩踏。**每个新进场的同事先读这一页**。
> 最后更新：2026-12-17

## 1. 现在有几个人在动这个仓库

| 线 | 负责范围 | 工作目录 | 分支 |
| --- | --- | --- | --- |
| A | 编辑器内核：布局/断行/查找替换/数据安全 | `D:\dev\MarkDocs` | `master` |
| B | 项目索引 / 快速打开 / 图片按项目根解析 | `D:\dev\MarkDocs-b`（worktree） | `p7/b-index` |
| C | 导出：HTML / DOCX / EPUB / 打印 / 静态站 | `D:\dev\MarkDocs` | `master` |
| D | UI 层：`main.rs` 拆分、视图、主题 | `D:\dev\MarkDocs` | `master` |

**B 线单独开 worktree 的原因（重要）**：`crates/core/src/export/` 当时处于"声明了 `check/docx/epub/print/site` 五个模块但文件还没建"的中间状态，整个 `markdocs-core` 编不过，同目录里任何人都无法跑 `cargo test`。所以 B 线用 `git worktree add D:\dev\MarkDocs-b -b p7/b-index master` 隔离出来。

**给 C 线的请求**：`export/mod.rs` 一旦动了 `mod` 声明，请在同一批改动里把对应文件建出来再提交；中途不要在工作区停留超过一次编译周期。如果不得不留，先在微信/群里说一声"core 暂时编不过，别 pull 别 build"。

## 2. 文件归属表（谁可以改什么）

| 路径 | 归属 | 规则 |
| --- | --- | --- |
| `crates/core/src/export/**` | C | A/B/D 不碰 |
| `crates/core/src/index.rs`、`project.rs` | B | A 只读 |
| `crates/core/src/layout*.rs`、`inline.rs`、`editor.rs` | A | 其他人只读 |
| `crates/app/src/main.rs` | D（B 只追加字段与 action） | **同一时间只能有一个人改** |
| `crates/app/src/palette.rs`（B 新建） | B | 独立文件，无冲突 |
| `crates/app/src/{theme,persist,drafts,fonts,image,outline,single,assoc,util}.rs` | 已拆分完成 | 各文件单一归属，见 TEAM_PLAN.md |
| `crates/core/src/model.rs` | 所有人 | **只许追加字段/方法，不许改已有签名** |
| `crates/core/src/lib.rs` | 所有人 | **只许追加 `pub mod`** |
| `Cargo.toml` / `Cargo.lock` | 集成者 | 加依赖先打招呼 |

只有 4 个共享文件（`main.rs`、`model.rs`、`lib.rs`、`Cargo.toml`），其余全是"一人一文件"，正常不会冲突。

## 3. 提交纪律（血泪教训）

1. **不要 `git add -A` / `git add .`**。只 add 自己改的文件。工作区里有别人未提交的半成品时，`-A` 会把别人的中间状态一起提交。
2. **不要 `git checkout -- <别人的文件>`**。之前有人为救编译错误回滚 `main.rs`，把同一时刻另一个人的改动冲掉了。
3. 提交前跑 `cargo test --workspace`；编不过说明是别人的错，先沟通，不要自己动手"修"别人的模块。
4. 提交信息写清线号，例如 `P7-B2 Ctrl+P 快速打开`，方便 `git log --oneline` 分线追溯。
5. 一份改动一次提交，粒度控制在"能编译 + 测试绿"。

## 4. 冻结接口（改动需全员同意）

```rust
// core::project
pub struct ProjectRoot { pub root: PathBuf, pub meta: Option<ProjectMeta>, pub chapters: Vec<Chapter> }
pub fn project_root_for(path: &Path) -> Option<ProjectRoot>;
pub fn resolve_image(doc_path: &Path, src: &str) -> Option<PathBuf>;

// core::index
pub struct WorkspaceIndex { .. }
impl WorkspaceIndex { pub fn build(v: Vec<FileEntry>) -> Self; pub fn search(&self, q: &str, limit: usize) -> Vec<Hit>; pub fn resolve_wiki(&self, name: &str) -> Result<&FileEntry, usize>; }

// core::export
pub struct ExportBundle { .. }
pub enum Target { Html, Docx, Epub, Print, Site }
```

## 5. 环境约定

- 工具链 `rust-toolchain.toml` = `1.98`（**不要用 1.98.1，损坏**）。
- 每条 PowerShell 先 `$env:Path += ";$env:USERPROFILE\.cargo\bin"`；本机 Bash 禁用。
- 跑 `cargo build` 前先 `Get-Process markdocs-app | Stop-Process -Force`，否则 exe 被占用报 `os error 5`。
- 每人的 `target/` 独立（worktree 内自带），别共享 `CARGO_TARGET_DIR`，会互相锁。
- 调试钩子统一 `MARKDOCS_*` 环境变量，新增钩子要写进 README。

## 6. 当前基线

- `master` = `ae01c1a`（C 线导出 core，见 `P7-C1`）→ `e9c9ae0`（已合并 `p7/b-index`，`P7-B2 Ctrl+P 快速打开 + 图片按项目根兜底`）→ `328f85d`（A 线数据安全三件 + 字数统计）→ `1c9bcab`（B 线 `core/project.rs`、`core/index.rs`）。
- 测试：core 205 + app 10 = **215 全绿**（含导出模块 43 项）。
- 索引实测（`cargo run --example indexbench`，1000 篇 / 4.9 MB）：建索引 271 ms、查询 3.3 ms → **决定不落盘**，首次 `Ctrl+P` 建一次。
- A 线剩余：中文行尾禁则、中西文自动间距、查找替换。
- B 线剩余：`[[wiki]]` 渲染与断链提示（索引侧 `resolve_wiki` 已就绪）——**worktree 里正在改 `main.rs` 与 `core/editor.rs`**。

## 7. 任务状态板（开工前先看这里；认领 / 进行中 / 完成都改这一节）

> 最后更新：2026-12-18 00:02（C/D 线会话）。**看到某项已标「进行中」或「已完成」就不要再开工，先沟通。**

| 线 | 任务 | 状态 | 落点 | 备注 |
| --- | --- | --- | --- | --- |
| C | `Book` / `Chapter` / `ExportBundle` / `Target` 模型 + wiki 唯一性表 + 图片打包 | **已完成** `ae01c1a` | `crates/core/src/export/book.rs` | 纯函数，零 FS 访问 |
| C | Word `.docx` 导出 | **已完成** `ae01c1a` | `export/docx.rs` | zip + WordprocessingML 常用子集 |
| C | EPUB 成书 | **已完成** `ae01c1a` | `export/epub.rs` | mimetype 首条 Stored；XHTML 自闭合 |
| C | 静态站点导出 | **已完成** `ae01c1a` | `export/site.rs` | 目录页 + 章节 HTML + 资源；wiki 转站内相对链接 |
| C | 打印友好 HTML（供系统打印成 PDF） | **已完成** `ae01c1a` | `export/print.rs` | 单页、图片内嵌 data URI |
| C | 导出前只读检查（断链/缺图/同名/空章） | **已完成** `ae01c1a` | `export/check.rs` | 只列清单，不自动修 |
| C | 导出产物真实文件校验（示例书试导 docx/epub/site） | **已完成** `ae01c1a` | `examples/export_demo.rs` | 外部 zip/XML：EPUB mimetype Stored 首条、全 XML 良构、docx 解包/嵌入图、站点相对链接 |
| C | 导出入口接入 app（Book 组装 + 写盘 + 菜单导出组） | 未开始 | 需改 `main.rs` | **等 B 线让出 `main.rs`** |
| D | `main.rs` 剩余拆分（tab/render/doc_element/runs/text_input/file 等） | 未开始 | `app/*.rs` | **等 B 线合入 palette 改动后再动 `main.rs`** |
| D | 菜单栏四组下拉 | 未开始 | `app/menu.rs` | 依赖上一条拆分 |
| D | 状态栏升级（本篇字数 / 项目字数 / 保存状态） | 未开始 | `app/status.rs` | 数据侧 `word_count()` 已有 |
| D | 标签栏按项目恢复 | 未开始 | `app/tab.rs` + `persist.rs` | 复用现有 session |
| D | 项目文件树 `nav.rs` | 未开始 | `app/nav.rs` | 与 B 线共用文件（数据侧 B / 渲染 D），等 B 线落位 |

**当前占用**：B 线已把 `P7-B2`（`e9c9ae0`）合入 master，随后在 worktree `D:/dev/MarkDocs-b` 继续做 `[[wiki]]` 渲染（改 `main.rs` + `core/editor.rs`，00:00 仍在写）。**`main.rs` 仍被 B 线占用**：C 线 UI 接线与 D 线拆分继续等待，期间只做 `crates/core/export/**` 与状态同步。