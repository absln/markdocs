# MarkDocs 功能范围与完成度

> 口径：本文档只记录功能、状态与实现依据。`PRODUCT_ADVICE.md`、`DESIGN_RESEARCH.md` 等早期讨论文档里涉及定位与取舍的表述不作为开发约束；功能范围以本表为准。
> 状态两态：**已有** = 代码已实现且有测试；**待开发** = 已确定要做但没做。
> 本表按 0.2.20（2026-12-23）的实现逐项核对过一遍，旧版里大批标「待开发」的项其实早就落地了，已纠正。

## 一、能力概述

- **导入并编辑**：PDF / Word(.docx) / HTML 打开后转换为同目录同名的 `.md`，直接在其中编辑。
- **Markdown 编辑**：所见即所得（打完标记当场渲染）、中文排版、长文性能、多标签、大纲、查找替换、整篇源码模式。
- **项目组织**：以 `.git` 为依据向上探测项目根（`project.md` 退成可选补充），图片递归查找、`[[wiki]]` 互链与反链、内存索引 + `Ctrl+P` 快速打开、改名保引用、按项目恢复现场。
- **多形态导出**：单篇 HTML / Word / PDF；整书 HTML / Word / PDF / EPUB / 静态网站。

数据契约：磁盘 `.md` 是唯一权威源；笔记目录不写缓存或私有格式（唯一例外是可选的 `project.md`）；核心编辑不依赖账号与网络，只有检查更新与下载远程图片才联网。

---

## 二、功能全表

### A. 写作与编辑

| 功能 | 状态 | 说明 / 依据 |
| --- | --- | --- |
| 标准 Markdown（标题/粗斜体/列表/嵌套任务/引用/表格/代码/链接/引用式链接/裸地址/脚注/分割线） | 已有 | `inline.rs`，原地读写 `.md` |
| 行间数学公式、行内公式 `$…$`、Mermaid flowchart 子集 | 已有 | `math.rs` / `mermaid.rs` |
| 块级图片、行内图片、代码块折叠与语法着色 | 已有 | 17 种语言，`highlight.rs` |
| 中文行首禁则、UTF-8/UTF-16/字素簇三套偏移量、IME 组合 | 已有 | `offsets.rs`，输入不跳光标 |
| 中文行尾禁则、标点挤压、中西文自动间距（盘古之白） | 已有 | `layout.rs`：`PUNCT_SQUEEZE = 0.25`、行尾禁字表、`cjk_space` |
| 撤销输入合并（同块 + 落点相接 + 600ms 窗口），撤销栈上限 512 | 已有 | `editor.rs::push_text_undo_merged` |
| 查找 / 查找替换（单篇，`Ctrl+F` / `Ctrl+H`，Tab 切换、`Ctrl+Enter` 全部替换） | 已有 | `editor.rs::find_all` / `replace_all` + `render.rs` 浮层 |
| 字数统计（本篇 / 项目总字数） | 已有 | `status.rs::word_summary`，项目口径向下扫全库 md |
| `Ctrl+F`、智能行首行尾、多标签拖拽重排、明暗主题、字号、行距 | 已有 | `main.rs::move_tab`、`theme.rs` |
| 整篇源码模式（`Ctrl+/`，回车续列表/引用前缀） | 已有 | `Editor::from_source` + `source_continue_prefix` |
| 编辑即渲染：停手 400ms 或换块时重解析光标块（`**粗体**`、段首 `# ` 当场生效） | 已有 | `editor.rs::settle_idle` / `settle_block` |
| 项目级查找替换（`Ctrl+Shift+H`，跨文件分组预览、逐文件/逐处勾选、先备份再写） | 已有 | `project_replace.rs`（扫描/计划/备份写盘 + 哈希校验）、`projfind.rs`（勾选与视口）、面板在 `render.rs` |
| 剪贴板语义（复制同时写 Markdown 与 `CF_HTML`、智能粘贴 HTML→Markdown、粘贴为纯文本、复制为 Markdown/HTML） | 已有 | `app/src/clipboard.rs`（Win32 一次开剪贴板写两种格式）+ `editor.rs::copy_markdown/copy_html`（选区切片） |
| 图片粘贴（截图直接粘，落 `<文档名>.assets/`，BMP 转 PNG） | 已有 | `main.rs::paste_image` |
| 格式快捷键（斜体 / 行内代码 / 删除线 / 链接 / 一至六级标题 / 正文 / 标题升降级 / 清除格式） | 已有 | `editor.rs::set_heading`、`shift_heading`、`clear_style`、`wrap_with`、`link_selection` |
| 选区语义（选词 / 选行 / 选同样式段 / 选整段 / 整段上下移动） | 已有 | `editor.rs::select_word`、`select_line`、`select_style_range`、`select_paragraph`、`move_block` |
| 自动配对（括号与引号补右符、跳过闭合、包裹选区、退格删空对；IME 组合中不触发） | 已有 | `editor.rs::typed`、`pair_backspace` |
| 专注 / 打字机 / 禅模式 + 全屏（状态写 `ui.txt`） | 已有 | `draw.rs` 淡化层、`main.rs::center_caret`、`render.rs` 收 chrome |

### B. 项目组织与关联

| 功能 | 状态 | 说明 / 依据 |
| --- | --- | --- |
| 项目根探测以 `.git` 为依据（目录或 worktree/submodule 的 gitdir 文件），其次 `project.md`，就近优先 | 已有 | `project.rs::project_root_for`，三条测试 |
| `project.md` 元数据（`title` / `author` / `desc` / `封面`·`cover`）与章节清单 | 已有 | `project.rs::parse_project`，扁平 `key: value` |
| 图片按相对路径找不到时回退项目根递归搜同名 | 已有 | `project.rs::resolve_image` + `image.rs` |
| 原生 `[[wiki]]` 互链（支持 `[[名|别名]]`，断链标红） | 已有 | `index.rs::wiki_links`、`inline.rs` 三段测试 |
| 反向链接面板（当前文档被谁引用，可上下跳转） | 已有 | `palette.rs::load_backlinks` |
| `Ctrl+P` 快速打开（按文件名/标题/正文打分，带命中片段） | 已有 | `index.rs::WorkspaceIndex`，内存索引、开项目时后台建 |
| 改名保引用（`Ctrl+Shift+M` 改全库 `[[…]]` 与链接） | 已有 | `RenamePlan`，一次跨文件撤销 |
| 按项目恢复现场（每个项目各记一份标签与活动页） | 已有 | `main.rs::save_session` + `project_session_save` |
| 导出前只读检查（断链 / 缺图 / 空章节，给清单不自动修） | 已有 | `export/check.rs`，`ExportBundle.warnings` |
| 索引落盘（`%APPDATA%\MarkDocs\index\<项目根哈希>.txt`，按 mtime/size 增量重扫） | 已有 | `index.rs::encode_cache/decode_cache` + `palette.rs::rebuild` |

### C. 导入与导出

| 能力 | 状态 | 说明 / 依据 |
| --- | --- | --- |
| 导入 PDF / Word `.docx` / HTML → 同目录同名 `.md` 并落盘编辑 | 已有 | `import.rs`，原文件只读不覆盖 |
| 导出 HTML（单篇） | 已有 | `export/mod.rs`，`Ctrl+Shift+E` |
| 导出 Word `.docx`（单篇 / 整书） | 已有 | `export/docx.rs`（自带 OOXML 写入，无外部依赖） |
| 导出 PDF（单篇 / 整书） | 已有 | `export/print.rs` 生成 HTML 后调系统 Edge/Chrome headless 打印；`MARKDOCS_BROWSER` 可指定 |
| 生成 EPUB 电子书 | 已有 | `export/epub.rs`：spine + manifest + 图片打包 + nav |
| 生成静态网站（目录页 + 章节页 + 图片 + 站内互链） | 已有 | `export/site.rs`，`index.html + chapters/ + assets/` |
| 导出菜单按「当前文档 / 整个项目」两套 | 已有 | 0.2.20 起：当前文档 HTML/Word/PDF，整书 HTML/Word/PDF/EPUB/静态网站 |

所有导出物共用同一批 `.md` 与项目清单，不改写源文件，可反复生成。

### D. 窗口与安全

| 功能 | 状态 | 说明 / 依据 |
| --- | --- | --- |
| 经典三组菜单栏（文件 / 编辑 / 视图，导出在文件的子菜单里） | 已有 | `menu.rs`：文件（新建/打开/最近/导入/保存/另存为/改名/关标签/导出当前文档▸/导出整个项目▸/退出）、编辑（撤销/重做/查找/替换/全选/加粗/图片上传图床）、视图（导航/大纲/反链/源码模式/主题/字号/关于） |
| Tab 栏（可拖拽重排、中键关闭）、篇内大纲（跟随滚动/过滤/折叠） | 已有 | `tab.rs`、`outline.rs`、`draw.rs` |
| 项目文件树导航 + 侧栏宽度可拖（150–480，落盘 `navw=`） | 已有 | `nav.rs`、`persist.rs` |
| 状态栏（本篇/项目字数、保存状态、查找提示） | 已有 | `status.rs` |
| `.md` 关联注册（`--register`） | 已有 | `assoc.rs` |
| 崩溃草稿（脏内容写 `%APPDATA%\MarkDocs\drafts`，保存成功即删） | 已有 | `drafts.rs` |
| 外部改动冲突提示（保存前比 mtime，提示「再按一次覆盖」） | 已有 | `main.rs::save`，不做自动合并 |
| 保存失败明确报错（只读/磁盘满/路径失效） | 已有 | `写入失败：…` 落到状态栏 |
| 「关于」页对齐 DbGlass：身份卡（图标 / 名称 / 版本徽标 / 一句话）+ GitHub 仓库行 + 软件更新卡（更新源下拉、状态行、带字节数的下载进度条、检查更新 / 安装更新）+ 更新日志卡（可复制）；标题栏 ⚙ 上有新版本圆点 | 已有 | `settings.rs`、`update.rs`、`changelog.rs`、`net.rs::get_stream` |
| 界面语言（中文 / English，`langs/*.jsonc` 可加第三语言） | 已有 | `i18n.rs` |
| 主题（明/暗/跟随系统 + 主题文件） | 已有 | `theme.rs`、`theme_file.rs` |
| 绿色版包（Windows zip / Linux tar.gz / macOS .app tar.gz，六平台） | 已有 | `scripts/release.ps1` + CI |
| 快捷键自定义（单键，无备选键；落 `%APPDATA%\MarkDocs\keymap.txt`） | 已有 | `keymap.rs` + 设置窗快捷键页 |
| **真人试用（3–5 人）与两个原始留存指标** | 待开发 | 产品动作，不由代码决定 |

---

## 三、待评估能力

按后续需求评估排期：关系图谱、未链接提醒、可编辑属性面板、标签/分类体系、账号、云同步、多人协作、插件运行时、右侧属性面板、分屏/多栏、minimap、终端、标签分组、多工作区、Canvas 白板、手绘、自动格式化/lint、AI 写作、Mermaid 新图种、公式扩展、代码语言扩展、导入保真增强、章节拖拽排序、菜单内重命名入口。

---

## 四、完成度结论（2026-12-24，0.3.0）

原计划六个批次（数据安全 → 视图拆分 → 项目与编辑 → 索引 → 导出 → 分发）全部落地：

1. 数据安全三件 + 撤销合并：草稿恢复、外部改动提示、保存失败报错、连续输入合并撤销。
2. 视图层拆分与菜单栏、项目文件树、状态栏升级、侧栏可拖。
3. `.git` 项目根、`project.md` 元数据、图片递归、`[[wiki]]`、反链、查找替换（当前文档 / 整个项目）、中文行尾禁则与标点挤压。
4. 内存索引 + `Ctrl+P`、索引落盘、改名保引用、按项目恢复现场、快捷键自定义。
5. EPUB、导出前检查、Word `.docx`、PDF、静态网站。
6. 绿色版六平台包、版本/关于、检查更新与安装更新、中英双语。

**0.3.0 又补了一批「对齐 Typora 手感」**：剪贴板语义与图片粘贴、格式快捷键与选区语义、自动配对、专注/打字机/禅三种写作模式（见 `docs/PLAN-0.3-TYPORA-PARITY.md` 第一档）。

「导出到哪」的首次引导、账号体系、云同步仍在待评估。

**性能红线复查**：输入 P50 未退化（单块重排，`layout.relayout` 只碰改动块）；1000 篇索引在后台建，关键路径零等待；`prepaint` 1–2ms、开窗 51ms 量级仍是实测值。

---

## 五、实现检查项

1. 是否改写用户未编辑的 `.md` 字节？—— 否：未编辑块带 `source`，序列化原样写回。
2. 笔记目录是否出现缓存、配置或私有文件？—— 否：草稿、索引、`ui.txt`、`session.txt` 全在 `%APPDATA%\MarkDocs`。
3. 关键路径是否等待后台索引？—— 否。
4. 索引是否可删可重建？—— 是（`%APPDATA%\MarkDocs\index\` 整目录删掉即重建）。
5. 导出与发布物是否可重复生成且不改源？—— 是。
