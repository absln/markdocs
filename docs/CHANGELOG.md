# 更新记录

版本号跟着 `Cargo.toml` 走，按 [SemVer](https://semver.org/lang/zh-CN/)：`0.x` 阶段认为「已能日常使用」才发 `1.0`。

## 0.2.0 — 未发布

「借 DbGlass / Velotype 的界面手艺」：把标题栏收归自绘，为后面把标签页搬上标题栏腾地方。

### 自绘标题栏（T6）

- **隐藏系统标题栏**，自绘一条 40px 高的深色标题栏：左边品牌 + 版本，接着「文件 / 编辑 / 视图 / 导出」四组菜单；右边当前项目名，最右是三个窗口按钮（最小化 / 最大化还原 / 关闭），深色主题下自动换色。
- **拖动 / 双击最大化**靠 `WindowControlArea::Drag`，按钮各自 `WindowControlArea::{Min,Max,Close}` 并 `occlude()`，点按钮不会误拖窗口。
- **四边缩放**：`WM_NCHITTEST` 子类化补上无边框窗口的八方向拖拽热区（6px 可视 / 系统边框宽度），最大化时自动让位；移植自 DbGlass 的 `win_resize.rs`。
- **DPI**：启动即声明 Per-Monitor V2 感知；标题栏宽度直接取 `viewport_size()`（gpui 给的就是逻辑像素），窄窗口（< 480 逻辑像素）时品牌区自动让位，保证窗口按钮不会被挤出可视区。200% 缩放下窗口、正文版心、状态栏全部正常（早先「右侧被裁」是截图工具未声明 DPI 感知造成的假象，不是渲染问题）。

### 标签栏并入标题栏（T7）

- **一条 40px 顶栏装完所有东西**：品牌 · 文件/编辑/视图/导出 · 标签页 · 项目名 · 窗口按钮。原来的独立标签栏整条删掉，正文多出约 30px 高度。
- 标签等宽自适应：封顶 220、挤到 40 就到底；活动标签用页面底色「浮起来」+ 顶部 2px 强调色，脏数据打红点，每个标签自带 ×。
- 行为一个不丢：点标签切换、拖拽重排、关闭单个、滚轮在标签间循环切换。
- **空间不够先收品牌名**：菜单 208 + 按钮 120 之后标签区不足 300 逻辑像素就不再画品牌，宽度全给标签（窄窗口下也不会只剩一个「RE…」）。
- 绕过 gpui 0.3.0 的一个坑：`overflow_hidden` 裁不住兄弟节点上的背景绘制，标签超宽会糊到窗口按钮上。改成显式算宽度（`bar_w − 左 − 右`），并保证「标签数 × 标签宽 ≤ 区域宽」。

### 标题栏快捷按钮 + 设置浮层（T8）

- 标题栏右侧常驻 `◐`（明暗切换）和 `⚙`（设置浮层），和 Chrome 一样伸手就够得着。
- 设置浮层四项，**改完立刻生效、自动记住**（写 `%APPDATA%\MarkDocs\ui.txt`，不重启）：
  - 字号 `A− / A+`（12–32px，快捷键 Ctrl+= / Ctrl+- 仍可用）
  - 行距 `− / +`（1.30–2.40 倍，新增可调；以前是写死的 1.75）
  - 主题（深色 / 浅色）
  - 语法标记：常显（每段都显示 `##`、`**`、反引号）/ 跟随光标（默认，只有当前段落显示）
- 字号和行距变化会重排所有标签页，不只是当前这篇。

### 修：标题栏上的东西点不动（T6/T7 遗留）

- 整行是 `WindowControlArea::Drag`，命中测试会一路落到整行、返回 `HTCAPTION` —— 菜单、标签、右上角按钮全都收不到点击，看起来「点了没反应」。
- 给每个可交互元素补上 `.occlude()`，命中链在它们身上就停住；窗口按钮本身有 `HTMIN/HTMAX/HTCLOSE`，不受影响。
- 浮层（设置、菜单下拉）也补了 `occlude`：否则点浮层的空白处，点击会穿到下面的正文，顺手把光标挪走。

### 外置主题（T9）

- **主题可以放在文件夹里**：`%APPDATA%\MarkDocs\themes\*.jsonc`，一个文件一套配色。只写想改的字段，没写的自动继承内置深色 / 浅色。
- 认这些字段：`page`（底色）、`text`、`ghost`、`accent`、`code_bg`、`code_text`、`table_line`、`outline_bg`、`status_sep`、`selection`、`hit`、`muted`、`dirty`、`danger`、`diagram_line` 等 31 个（写错字段名会被拦下并提示）。
- 颜色三种写法都行：`16777215`、`"#ffffff"`、`"0xffffff"`；文件支持 `//`、`/* */` 注释和尾逗号（JSONC）。
- 切换在设置浮层里：「主题文件」一行显示当前主题，`下一个` 在「内置 + 目录里每个主题」之间轮换，`重载` 重新读盘（改完文件不用重启）。选择记进 `ui.txt` 的 `theme=`，下次启动自动恢复。
- **切换不重建窗口、不重排正文**：整个配色表是热替换的，切过去当场全变。
- 目录为空时自动放一份带注释的 `示例.jsonc` 打样；文件写坏、字段名不认，不崩——状态栏说明原因，继续用上一套配色。

## 0.1.2 — 2026-12-19

「借 Velotype 的长处补自己的短板」：守住不丢字节的底线、把打印稿做干净、给性能和交互测试补上护栏。功能边界没变，所以是补丁版本。

### 编辑内核

- **不认识的语法不再被改写**：新增 `BlockKind::Raw` 原文块，`:::note` 这类容器围栏、`<!-- -->` HTML 注释块、`!!! note` MkDocs 提示块（含其四空格缩进正文）整行原样吃进来，一格字节都不动；`serialize_document` 让相邻原文块按紧凑方式拼接，读进来再写出去和原文件逐字节相同（加了 round-trip 单测兜底）。以前这类内容会被当成普通段落重排，`*  奇怪空格` 会被规整成 `- `。
- 导出侧同步：HTML 里是 `<pre class="raw">`，DOCX 里是等宽纯文本段落，标记原样保留。

### 打印 / PDF

- 打印 CSS 补三条细节：`print-color-adjust: exact`（灰底代码块、表头底色不被浏览器「省墨」刷白）、`break-inside: avoid`（代码块/引用/表格/图片不从中间劈成两页）、`break-after: avoid`（标题不孤零零留在页底）。
- 表格翻页时重复表头（`thead { display: table-header-group }`）。

### 质量

- 新增 `crates/app/src/tests_ui.rs`：用 gpui 的 `TestAppContext` 做无窗口交互测试（点击命中、快捷键派发到动作、模拟鼠标按下到底层窗口），三个冒烟用例先立住，后续交互改动有护栏。
- 新增 `crates/core/benches/perf.rs`（criterion）：30k 字符语料下 `parse_document` 1.70 ms、`serialize_document` 87 µs、`to_html` 同量级，`cargo bench -p markdocs-core --bench perf` 一键复测，改解析器后能立刻看出有没有退化。
- 按新的 `rustfmt.toml`（`max_width = 100`）统一格式化全仓库；`cargo test --workspace` = core 234 + app 38 全绿，`cargo build --release` 零告警。
- 已知缺口：本机 1.100.1 工具链没装 clippy 组件，`cargo clippy` 暂时跑不了（`rustup component add clippy` 后可补）。

## 0.1.3 — 未发布

（0.1.2 之后的新改动记在这里）

- **导出 PDF 真的出 PDF 了**（已随 0.1.2 之前的提交 `e7ec91c` 落地，这里补记）：以前「导出 PDF」只是把 A4 打印版 HTML 存成 `*-打印页.html`，要用户自己去浏览器里打印另存。现在导出面板的 `PDF` 先排版成打印版 HTML，再交给系统里已有的 Edge / Chrome 跑 `--headless=new --print-to-pdf`（独立临时 profile、120 s 超时），产物校验前 5 字节为 `%PDF-` 才认，文件名是 `{文档名}.pdf`；状态栏回填体积。找不到浏览器时退回存打印页 HTML 并说明原因。可用 `MARKDOCS_BROWSER` 指定浏览器 exe。
- 打印版长代码行从「被右边缘截断」改成折行；导出面板与菜单文案「PDF（打印页）」统一改成「PDF」。
- 测试代码适配 edition 2024：`std::env::set_var` / `remove_var` 包进 `unsafe`。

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