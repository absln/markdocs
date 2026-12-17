# MarkDocs 并行开发 · 协作同步卡

> 用途：多人同时改 `D:\dev\MarkDocs` 时避免互相踩踏。**每个新进场的同事先读这一页**。
> 最后更新：2026-12-18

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
- 两个 worktree 同时开着 app 调试时，给其中一个设 `MARKDOCS_INSTANCE_PORT=<别的端口>`：单实例回环端口是全局的，不隔离的话后启动的实例会把文件转给先跑的实例然后自己退出（`shot.ps1` 已优先抓本目录进程）。

## 6. 当前基线

- `master` = `126db64`（C/D 线：导出接入 app + D 线 UI 全部）。历史：`e4af6c5`（B 线 wiki 结构化链接）→ `d798afc`（A 线避尾）→ `a67121b` 状态板 → `e9c9ae0` → `ae01c1a`/`4b78c0c`。
- 测试：core 214 + app 29 全绿（`cargo test --workspace`，2026-12-18）。
- 索引实测（`cargo run --example indexbench`，1000 篇 / 4.9 MB）：建索引 271 ms、查询 3.3 ms → **决定不落盘**，首次 `Ctrl+P` 建一次。
- A 线剩余：中文行尾禁则、中西文自动间距。
- B 线剩余：`[[wiki]]` 渲染与断链提示（索引侧 `resolve_wiki` 已就绪）。

## 7. 任务状态板（开工前先看这里；认领 / 进行中 / 完成都改这一节）

> 最后更新：2026-12-18 00:40（C/D 线会话，C/D 已全部提交 `126db64`）。**看到某项已标「进行中」或「已完成」就不要再开工，先沟通。**

| 线 | 任务 | 状态 | 落点 | 备注 |
| --- | --- | --- | --- | --- |
| C | `Book` / `Chapter` / `ExportBundle` / `Target` 模型 + wiki 唯一性表 + 图片打包 | **已完成** `ae01c1a` | `crates/core/src/export/book.rs` | 纯函数，零 FS 访问 |
| C | Word `.docx` 导出 | **已完成** `ae01c1a` | `export/docx.rs` | zip + WordprocessingML 常用子集 |
| C | EPUB 成书 | **已完成** `ae01c1a` | `export/epub.rs` | mimetype 首条 Stored；XHTML 自闭合 |
| C | 静态站点导出 | **已完成** `ae01c1a` | `export/site.rs` | 目录页 + 章节 HTML + 资源；wiki 转站内相对链接 |
| C | 打印友好 HTML（供系统打印成 PDF） | **已完成** `ae01c1a` | `export/print.rs` | 单页、图片内嵌 data URI |
| C | 导出前只读检查（断链/缺图/同名/空章） | **已完成** `ae01c1a` | `export/check.rs` | 只列清单，不自动修 |
| C | 导出产物真实文件校验（示例书试导 docx/epub/site） | **已完成** `ae01c1a` | `examples/export_demo.rs` | 外部 zip/XML：EPUB mimetype Stored 首条、全 XML 良构、docx 解包/嵌入图、站点相对链接 |
| C | 导出入口接入 app（Book 组装 + 写盘 + 导出面板/动作） | **已完成** `126db64` | 新建 `app/book_export.rs` + 改 `main.rs` | Book 组装 + 导出面板（Ctrl+Shift+B）+ 菜单六项导出 + `MARKDOCS_EXPORT_BOOK` 钩子；导出不改写源 .md |
| D | `main.rs` 剩余拆分（tab/render/doc_element/runs/text_input/file 等） | **已完成**（本轮范围）`126db64` | `app/tab.rs`、`app/menu.rs`、`app/status.rs`、`app/nav.rs`、`app/book_export.rs` | 已拆出 Doc/标签/拖拽/恢复计划、菜单数据、状态栏文案、项目文件树、导出接入；`render`/`DocElement` 绘制仍在 `main.rs` |
| D | 菜单栏四组下拉 | **已完成** `126db64` | `app/menu.rs` + `main.rs` 渲染/`run_menu` | 文件/编辑/视图/导出；视图→项目导航 Ctrl+Shift+N、导出→导出面板 Ctrl+Shift+B |
| D | 状态栏升级（本篇字数 / 项目字数 / 保存状态） | **已完成** `126db64` | `app/status.rs` + `main.rs` | 右侧 `本篇 N 字 · 项目 M 字 · 已保存/● 未保存` + 反馈；左侧单行提示带截断 |
| D | 标签栏按项目恢复 | **已完成** `126db64` | `app/tab.rs` + `persist.rs` | 项目会话 `%APPDATA%\MarkDocs\projects\<hash>.txt`（`MARKDOCS_SESSION_DIR` 可改目录）；启动按项目补开标签 |
| D | 项目文件树 `nav.rs` | **已完成** `126db64` | `app/nav.rs` + `main.rs` | `project.md` 根递归扫 `.md`（目录优先、跳过隐藏/target/node_modules），点击打开；顶栏右侧项目名可开关 |
| D | 浮层/菜单细节与调试钩子 | **已完成** `126db64` | `main.rs`、`shot.ps1`、`persist.rs` | 面板局部行高压紧适配小窗口；关于面板双列；单实例端口支持 `MARKDOCS_INSTANCE_PORT`；截图见 `markdocs-{project-ui,menu-export,export-panel,about,view-menu}.png` |

**当前占用**：**无人占用 `main.rs`**。C/D 线已全部提交（`126db64`，含一并带入的 B 线 wiki 渲染未提交改动：`palette.rs` `wiki_target`、`theme.rs` `wiki_link`、`main.rs` wiki 链接渲染）。B 线可合入；后续如需再动 `main.rs` 先在本节留一句。