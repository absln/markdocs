# 更新记录

版本号跟着 `Cargo.toml` 走，按 [SemVer](https://semver.org/lang/zh-CN/)：`0.x` 阶段认为「已能日常使用」才发 `1.0`。

## 0.1.1 — 2026-12-18

同功能、纯内部整理：把 0.1.0 遗留的巨型 `main.rs` 拆开，行为没有任何变化（同一份文档在 0.1.0 与 0.1.1 下渲染像素一致）。

### 结构

- `crates/app/src/main.rs` 6316 → 3115 行：只留状态、输入事件、动作、快捷键接线与启动流程
- 新增 `crates/app/src/draw.rs`（1788 行）：`FramePlan`（这一帧可见块 + 每行字节区间）、`DocElement` 的 prepaint 量宽与 paint 绘制、行内/代码着色 run 的组装、`BlockDisplay` 的显示串与样式段
- 新增 `crates/app/src/render.rs`（1438 行）：`impl Render for MarkDocs` 整棵组件树（菜单、标签栏、侧栏、大纲、状态栏、各浮层）
- 顺手修掉一处错位注释（`/// 把文档里的图片 URL 解析成本机路径` 原本悬在 `FramePlan` 上方，实际描述的是 `image::resolve_image_path`）
- 可见性只放开必要的几处（`DocElement`、`PrepaintState`、`task_box_at`、`plan_content_left`），其余保持模块私有；三个绘制相关单测（勾选框命中、链接独立 run、IME 组合串）搬进 `draw.rs` 与实现同文件

### 质量

- `cargo test --workspace`：core 231 + app 33 仍全绿；`cargo clippy --workspace --all-targets` 零告警；`cargo fmt --check` 零 diff

## 0.1.0 — 2026-12-18

首个完整可用的版本。目标不是功能多，而是"打开一篇真实的长文档、写两小时、不别扭"。

### 编辑内核

- 文档模型与渲染分离：`Block` 存剥掉标记的纯文本 + 样式区间，Markdown 只是序列化格式（原地读写，不产生第二份私有格式）
- 三套偏移量实时互转（UTF-8 / UTF-16 / 字素簇），覆盖组合附加符号、emoji、旗帜
- 段落级排版缓存 + Fenwick 前缀高度：一百万字符文档里敲一个字只重排那一段（P50 0.0026 ms）
- 首屏先排、其余按帧补齐（每帧 1 ms），改窗口宽度不再全排
- 光标处语法显形（幽灵标记若隐若现）、撤销合并、智能 Home/End、上下键按列穿行
- 中文输入法组合态：拼音占位、下划线、Esc 取消

### 结构与语法

- 标题、粗体/斜体/删除线/行内码、列表（含嵌套层级与 Tab 改级）、任务列表、表格（可编辑、单元格内行内样式、折行）、引用（嵌套竖线）、脚注、引用式链接与裸地址、四空格缩进代码块、代码块语言标签条与折叠
- 行内公式 `$…$` 与行间公式：自研 LaTeX 子集解析 + TeX 盒子模型排版（分式、根号、上下标、求和上下限、希腊字母）
- Mermaid flowchart 子集：自研解析 + 分层布局，不跑外部渲染器

### 中文排版

- 避头尾（行首禁则 / 行尾禁则）
- 中西文自动间距（盘古之白）0.16em，只在汉字与拉丁字母数字直接相接处，代码与表格不参与
- 全角收尾标点挤压 0.25em（`,` `。` `、` `：` `；` `！` `？` `）》」` 等），表格与行内代码不参与
- 两项都可关（`MARKDOCS_PANGU=0` / `MARKDOCS_PUNCT=0`），有对拍稿与截图

### 文档工程

- `project.md` 项目根、项目文件树、跨文件索引（1000 篇实测建索引 271 ms、查询 3.3 ms，因此不落盘）
- `Ctrl+P` 快速打开（单一列表 + 模糊匹配）
- 双链 `[[目标]]` / `[[目标|别名]]`、断链标红、`Ctrl+点击` 跳转、反向链接面板
- 改名保引用：改 `[[双链]]` 与 `[文字](旧.md#锚点)`，保留别名/目录/锚点，跳过代码，哈希不符的文件进 `skipped` 不静默改

### 视图与工程

- 多标签（关闭、拖拽重排、按项目恢复）、大纲侧栏（跟随滚动 + 关键词过滤）、最近打开、拖拽打开
- 明暗主题、字号可调、主题与字号持久化
- 拆分：`menu.rs` / `status.rs` / `nav.rs` / `tab.rs` / `book_export.rs` / `palette.rs` / `outline.rs` / `drafts.rs` / `image.rs` / `fonts.rs` / `single.rs` / `assoc.rs` 等

### 导入导出

- 导入：Word `.docx`（zip + WordprocessingML 常用子集）、PDF（文本层，按形态猜结构）、HTML → Markdown；打开后另存为「原文件名.md」
- 导出：单篇 HTML、Word `.docx`、EPUB、静态站点（目录页 + 章节 + 资源 + wiki 转站内链接）、打印友好 HTML（供系统打 PDF）、按项目整书四种形态一起出；导出前有只读检查（断链 / 缺图 / 同名章 / 空章）

### 分发

- 单实例（回环端口转发打开请求）、会话恢复、草稿兜底
- `.md` 文件关联：只写 `HKCU`（当前用户级、不需要管理员），带原关联备份、`--unregister` 还原、`Applications\MarkDocs.exe` 进「打开方式」列表；检测系统 `UserChoice`，被别的程序占着时明说，`--take-over` 可用于顶掉
- `package.ps1` 一条命令出绿色包（`strip` + `panic=abort`）：exe 12.3 MB / zip 5.5 MB

### 质量

- `cargo test --workspace`：core 231 + app 33 全绿
- `cargo clippy --workspace --all-targets` 零告警
- `cargo build -p markdocs-app` 零告警
- 物理按键与鼠标点击在本机抢不到前台，关键交互态都留了 `MARKDOCS_*` 环境变量钩子，配合 `shot.ps1` 截图取证