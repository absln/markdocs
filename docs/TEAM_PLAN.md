# MarkDocs P7 多人并行开发规划

> 依据：`FEATURE_SCOPE.md` + `IMPLEMENTATION_PLAN.md`，并按 2026-12-17 评审结论修正（撤销合并已在、PDF 走系统打印、发布不自建托管、`[[wiki]]` 定裸名+唯一性、章节清单降为可选覆盖、索引先测再定落盘）。
> 本文只回答一件事：**怎么把 P7 拆成能同时开工、互不打架的任务。**

---

## 零、结论先说

**能拆，但不是现在。** 当前 `crates/app/src/main.rs` 是 **5249 行单文件**，`impl MarkDocs`、`impl Element`、`impl Render`、`impl EntityInputHandler` 全在同一文件里，任何两个人同时改功能都会撞在同一个文件上——git 会天天冲突，冲突解决的成本超过开发本身。

所以并行度是：

| 状态 | 可并行人数 | 瓶颈 |
| --- | --- | --- |
| 现在（不拆） | 1 人（勉强 2 人：一人 core 一人 app，app 侧仍必撞） | main.rs 单文件 |
| 拆完母线后 | **4 人**（编辑器内核 / 项目索引 / 导出发布 / UI 骨架），文件零重叠 | 拆分本身 |

**拆分母线（Phase 0）必须由 1 人一次做完，3–4 天，期间其他人只做设计不落码。** 这不是浪费，是买并行度：拆完后每条线独占自己的文件，冲突面从「5249 行一个文件」降到「每线 3–5 个文件 + 4 个冻结接口」。

---

## 一、现状测绘（真实数字，2026-12-17）

### core

| 文件 | 行数 | 并行风险 |
| --- | --- | --- |
| `layout.rs` | 2341 | 高：A 线（中文排版）与 D 线（UI 尺寸）都要动 |
| `inline.rs` | 1900 | 中：A 线（查找替换）与 B 线（wiki 解析）都要动 |
| `editor.rs` | 1676 | 高：A 线独占 |
| `import.rs` | 1606 | 低：只读参考，不改 |
| `mermaid.rs` | 847 | 冻结 |
| `math.rs` | 803 | 冻结 |
| `model.rs` | 723 | **最高**：所有线都要读，任何线改结构都会波及其它线 |
| `export.rs` | 529 | 中：C 线独占（但要给 B 线留站点入口） |
| `highlight.rs` 219 / `offsets.rs` 207 / `cache.rs` 178 / `lib.rs` 28 | — | 低 |

### app

`main.rs` 5249 行，内部天然分块（行号即拆分边界）：

| 行段 | 内容 | 归属模块 |
| --- | --- | --- |
| 44–249 | `fs()` / `set_fs()` / `Theme` / `th()` | `theme.rs` |
| 250–273 | `TabDrag` / `TabGhost` | `tab.rs` |
| 274–362 | `Doc` / `MarkDocs` 结构体 / `Focusable` | `app.rs` |
| 363–431 | 大纲纯函数（`outline_row_index` 等 4 个） | `outline.rs` |
| 432–1534 | `impl MarkDocs`（约 1100 行行为） | 按职责拆到 `app.rs` / `tab.rs` / `file.rs` / `outline.rs` |
| 1534–1583 | `resolve_image_path` / `image_size` / `load_image` | `image.rs` |
| 1584–1713 | `FramePlan` / `BlockRef` / `DocElement` 等结构 | `doc_element.rs` |
| 1714–2958 | `impl Element for DocElement`（1240 行绘制） | `doc_element.rs` |
| 2958–3253 | `build_runs` / `build_code_runs` / `build_display` | `runs.rs` |
| 3254–3422 | `impl EntityInputHandler` | `text_input.rs` |
| 3423–3965 | `impl Render for MarkDocs` | `render.rs` |
| 3966–4040 | 字体加载与测宽 | `fonts.rs` |
| 4041–4180 | `load_source` / `write_assets` / `build_editor` / `build_doc_from_source` | `file.rs` |
| 4181–4228 | `sample_document` / `urlencode` | `util.rs` |
| 4229–4350 | `recent_*` / `ui_*` | `persist.rs` |
| 4351–4411 | 单实例（`forward_to_incoming` 等） | `single.rs` |
| 4412–4511 | 注册表关联（`reg_*` / `register_extension`） | `assoc.rs` |
| 4512–4554 | `session_*` | `persist.rs` |
| 4555– | `main()` | `main.rs`（保留） |

**关键可行性**：Rust 允许同一 crate 内对同一类型写多个 `impl` 块。所以拆完后：

```rust
// tab.rs
impl MarkDocs { fn switch_tab(..) / new_tab(..) / close_tab_at(..) }
// nav.rs
impl MarkDocs { fn nav_open(..) / nav_toggle(..) }
// menu.rs
impl MarkDocs { fn menu_file(..) / menu_export_word(..) }
```

每线只往**自己的 impl 文件**追加方法，`app.rs` 只在拆分期被改一次。这是把并行冲突真正降到零的机制，不是折中。

---

## 二、Phase 0：拆分母线（1 人，3–4 天，串行前置）

### 0.1 拆分顺序（每步都要求 `cargo build` 通过再进下一步）

1. **app 拆模块**（1.5 天）：按上表搬文件，先只搬不改逻辑。`main.rs` 只留 `mod` 声明 + `main()`。
2. **core 拆细分域**（1 天）：
   - `layout.rs` → `layout/{mod.rs, para.rs, table.rs, object.rs}`；`mod.rs` 只留 `Metrics` / `Line` / `Piece` / `ParaLayout` 公开类型
   - `inline.rs` → `inline/{mod.rs, scan.rs, serialize.rs}`；`scan.rs` 放 `scan_link` / `scan_inline_math` / `scan_bare_url` / `quote_depth` / `indent_level`
   - `editor.rs` 不拆（A 线独占），`model.rs` **不拆**（改它等于改全库，谁都不许动，只能追加字段）
3. **落接口桩**（1 天）：见 0.2，先写 `todo!()` + 单测骨架，让四条线能同时开工。
4. **回归与交付**（0.5 天）：
   - `cargo test --workspace` 必须仍是 core 158 + app 7 = **165 全绿**
   - `cargo run --release -q -p markdocs-core --example roundtrip`：`demo*.md` 全部逐字节一致
   - `cargo run --release -q -p markdocs-core --example bench`：输入 P50 不劣于 0.0040 ms
   - 3 张截图回归（主窗口 / 表格 / 公式）确认拆分没改视觉
   - 一条 commit：`P7-0 视图层与 core 分域拆分（无行为改动）`

### 0.2 冻结的四个接口（并行契约，改动需四人同意）

```rust
// core/project.rs —— B 线实现，A/C/D 只调用
pub const PROJECT_MARKER: &str = "project.md";
pub struct ProjectRoot { pub root: PathBuf, pub meta: HashMap<String, String>, pub chapters: Vec<String> }
pub fn project_root_for(path: &Path) -> Option<PathBuf>;   // 最近的胜出，盘符根为界
pub fn resolve_image(base_dir: &Path, root: Option<&Path>, url: &str) -> Option<PathBuf>;

// core/index.rs —— B 线实现
pub struct FileEntry { path, mtime, hash, title, headings, text, fields }
pub struct WorkspaceIndex { .. }
impl WorkspaceIndex {
    pub fn build(entries: Vec<FileEntry>) -> Self;
    pub fn search(&self, q: &str) -> Vec<Hit>;      // 单一列表，不搞前缀语法
}

// core/export/*.rs —— C 线实现
pub enum Target { Html, Docx, Epub, Site }
pub struct ExportBundle { pub files: Vec<(String, Vec<u8>)>, pub warnings: Vec<String> }
pub fn build_bundle(target: Target, book: &Book) -> ExportBundle;  // 不改写任何源 .md

// app/drafts.rs —— A 线实现
pub struct DraftStore;
impl DraftStore { pub fn put(&self, path: &Path, md: &str); pub fn take(&self, path: &Path) -> Option<String>; pub fn clear(&self, path: &Path); }
```

`Book` 是 C 线的输入模型：`chapters: Vec<(title, source_path, blocks)>` + `images: Vec<(url, bytes)>` + `meta`。由 app 层用 B 线的 `project_root_for` + `resolve_image` 组装后交给 C 线，**C 线不碰文件系统遍历**。

---

## 三、Phase 1：四条线并行（2 周）

### A 线 · 编辑器内核与数据安全（`crates/core/{editor,layout}` + `app/drafts.rs`）

| 任务 | 落点 | 验收 |
| --- | --- | --- |
| 崩溃草稿恢复 | `app/drafts.rs` 新建；`app.rs` 启动分支挂一次；`render.rs` 启动提示 | 强杀进程后重启，草稿原文回来；保存成功后 `drafts/` 里对应文件消失 |
| 外部改动冲突提示 | `file.rs::save_to()` 写盘前比 mtime/hash | 外部改文件后 Ctrl+S 弹二选一；"仍要覆盖"后文件内容为新 |
| 保存失败提示补强 | 同上 `Err` 分支 | 只读文件保存 → 明确提示 + 可重试，不静默 |
| 中文行尾禁则 + 中西文间距 | `layout/para.rs` | 单测：`「` `，` `。` 不出现在行首/行尾；`中文English` 自动加 1/4 em |
| 查找替换（单篇） | `inline/scan.rs` 复用 + `editor.rs` | 单测：替换后 roundtrip 保留未改动块；跨块替换计数正确 |
| 字数统计 | `editor.rs` 加 `word_count()` | 纯函数单测（中文按字、西文按词） |

**不碰**：`model.rs` 结构、`export.rs`、`index.rs`、`menu.rs`。

### B 线 · 项目组织与索引（`crates/core/{project,index}` + `app/nav.rs` `app/palette.rs`）

| 任务 | 落点 | 验收 |
| --- | --- | --- |
| `project_root_for` 向上探测 | `core/project.rs` 新建 | 单测：嵌套项目、无标记回退、盘符根边界 |
| 图片按项目根递归 | `core/project.rs::resolve_image` + `app/image.rs` 换调用 | `notes/` 与 `images/` 平级的图都能显示并写回相对路径 |
| **索引耗时前置测量** | `core/examples/indexbench.rs` 新建 | 造 1000 篇 md，打印冷扫耗时；>300ms 则落内存快照 |
| `index.rs` 纯函数 | `core/index.rs` | 单测：标题抽取、2-gram 中文检索、三档排序、幂等 |
| 后台扫描挂载 | `app/nav.rs` / `app.rs` 打开分支 | 1000 篇目录打开不卡；索引中状态只在面板打开时出现 |
| `Ctrl+P` 单一列表 | `app/palette.rs` 复用查找面板输入机制 | `MARKDOCS_PALETTE=1` 截图；索引未就绪降级为 recent + 目录文件名 |
| `[[wiki]]` 解析（裸名 + 唯一性） | `core/index.rs` 加 `resolve_wiki` | 单测：重名报歧义、断链不静默、`[[文字]]` 原样写回 |
| 重命名保引用 | `core/index.rs::rename_plan` + `app/nav.rs` | 单测覆盖 `IMPLEMENTATION_PLAN` 4.5 全部 6 条 |

**不碰**：`editor.rs`、`layout/`、`export/`。

### C 线 · 导出与发布（`crates/core/export/*`）

| 任务 | 落点 | 验收 |
| --- | --- | --- |
| `ExportBundle` 骨架 + `Book` 模型 | `core/export/mod.rs` | 单测：空书、单章、缺图三种输入 |
| Word `.docx` 导出 | `export/docx.rs` | 打开生成物在 Word 里标题/列表/表格/图片正常；`zip` 已有依赖 |
| EPUB 成书 | `export/epub.rs` | mimetype 首条目且 Stored；`content.opf` manifest 覆盖校验；中文文件名 |
| 静态站点 | `export/site.rs` | 生成目录可直接双击 index.html 浏览；`[[wiki]]` 转站内相对链接 |
| 打印友好 HTML + 调系统打印 | `export/print.rs` | 打印预览分页正常；文档明写"PDF 经系统打印获得" |
| 导出前只读检查 | `export/check.rs` | 断链/缺图/同名/空章列清单，不自动修 |

**约束**：全部纯函数 + 内存产物，**不写源目录**；文件系统遍历由 app 层用 B 线接口做好再传 `Book`。所以 C 线可以**从第一天就开工**，不等 B 线完成——先用假 `Book` 写单测。

### D 线 · UI 骨架（`app/{menu,nav,status,tab}.rs`）

| 任务 | 落点 | 验收 |
| --- | --- | --- |
| 经典四组菜单栏 | `app/menu.rs` 新建（自绘下拉 + 键盘） | 四组可开合、Esc 关闭、每项可点达，截图 1 张 |
| 项目文件树 | `app/nav.rs`（与 B 线共用文件，**职责切分见冲突规则**） | 探测到 `project.md` 才出现，可折叠，点击切换标签 |
| 状态栏升级 | `app/status.rs` | 字数/项目字数/保存状态；索引中状态仅发生时出现 |
| 标签栏补"按项目恢复" | `app/tab.rs` + `persist.rs` 加 `root=` 字段 | 复用现有 session，不新建第二套机制 |

**D 线依赖 A 线的 `word_count()` 和 B 线的 `project_root_for`** —— 用 0.2 的桩先写 UI，接口落地后接真。

---

## 四、冲突与合并规则（四人必须遵守，否则并行失效）

1. **文件归属表即权限表**。改别人的文件 = 先发消息，不许直接提交。
2. **共享文件只有 4 个**：`crates/core/src/lib.rs`、各 `mod.rs`、`Cargo.toml`、`app/app.rs`。由 Phase 0 的拆分者（集成者）独占，其他人要加 `mod` / 加依赖，提一句，由集成者改。
3. **`model.rs` 只许追加字段，不许改已有字段类型**。要改结构先开 10 分钟四人同步。
4. **`nav.rs` 由 B 线与 D 线共用**：B 线写"数据侧"（`nav_scan` / `nav_refresh` / 树的数据结构），D 线写"画法"（`nav_render`）。函数名前缀区分，互不覆盖。
5. **合并顺序**：每天先合 core（A→B→C），再合 app（D）。core 接口变了，app 侧由集成者统一修，不各自改。
6. **每人一条分支**：`p7/a-core`、`p7/b-index`、`p7/c-export`、`p7/d-ui`；每天 rebase 一次 master。
7. **节奏按你的偏好**：一天写完一批 → 一次 `cargo build` 修错 → 统一跑 `test` + `roundtrip` + 截图 → 一条 commit。不做"写一点测一点"。
8. **性能闸门**：任何人提交前跑一次 `bench`，P50 > 0.0050 ms 直接打回。

---

## 五、时间表（4 人，2.5 周）

| 周 | A 线 | B 线 | C 线 | D 线 |
| --- | --- | --- | --- | --- |
| W1 前半 | —（等拆分） | 设计 + 单测草稿 | `Book` 模型 + docx 单测 | 菜单栏原型（不落码） |
| W1 后半 | 草稿恢复 / 冲突 / 失败提示 | `project_root_for` + 图片递归 | docx 导出打通 | 菜单栏落码 |
| W2 前半 | 中文行尾禁则 + 间距 | indexbench 测量 → `index.rs` | EPUB 成书 | 文件树（数据侧等 B） |
| W2 后半 | 查找替换 + 字数统计 | `Ctrl+P` + `[[wiki]]` | 静态站点 + 打印 HTML | 状态栏 + 标签恢复 |
| W3 前半 | 重命名保引用联调（与 B） | 重命名保引用 | 导出前检查 + 联调 | 四组菜单收口 + 截图 |
| W3 后半 | 集成回归、文档、发布包、真人试用（全员） | | | |

**里程碑**：
- M1（W2 末）：四条线功能各自可演示
- M2（W3 中）：合并成一条可跑的 master，全套 165+ 测试绿
- M3（W3 末）：绿色版 zip + README + 三人试用反馈收集表

---

## 六、降级方案（人数不够时怎么排）

| 人数 | 排法 | 预计工期 |
| --- | --- | --- |
| 4 人 | 如上 | 2.5 周 |
| 3 人 | 砍 D 线（菜单栏降级为"快捷入口浮层"，文件树并入 B） | 3 周 |
| 2 人 | A 线 + B 线并行，C/D 顺延到 Phase 2 | 4 周 |
| 1 人 | 严格串行：Phase 0 → 数据安全 → 中文排版 → project/图片 → 菜单栏 → 索引 → 导出（docx→epub→site） → 发布包 | 7–8 周 |

**单人时唯一可省的并行收益**：Phase 0 的拆分仍然值得做（后续每个功能都少改 5000 行文件），但可以把 core 分域推迟，只做 app 拆模块。

---

## 七、风险清单（按概率×影响排序）

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| 索引 1000 篇冷扫远超预期（>1s） | 打开即卡，口碑崩塌 | B 线第一件事就是 indexbench 测量，超 300ms 立刻改落快照 |
| `model.rs` 被多线同时改 | 全库重编译、行为回归 | 只许追加字段；改结构需四人同步 |
| 菜单栏自绘下拉在 GPUI 里事件抢焦点 | 交互失灵（历史上合成事件打不到窗口） | D 线先做最小可点原型 + `MARKDOCS_MENU=1` 调试钩子截图 |
| EPUB 严格 XHTML 自闭合漏改 | 阅读器打不开 | 单测断言 `<hr/>` `<img .../>`；用 calibre/Edge 打开做人工验收 |
| PDF 期望落空 | 用户以为能一键出 PDF | 文档与 UI 文案统一写"经系统打印获得"，不承诺内置引擎 |
| 拆分期间冲突爆发（有人先动了 main.rs） | 拆分白做 | Phase 0 期间冻结 main.rs，其他人只写单测草稿在新文件里 |

---

## 八、我建议的第一步

先由我做 Phase 0 的 **app 拆模块**（0.1 的第 1 步），因为它是并行的唯一前置，且是纯机械搬迁、零行为改动、可用 165 个测试和 roundtrip 双重验证。做完这一条，四条线就能立刻同时开工。