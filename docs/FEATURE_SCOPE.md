# MarkDocs 功能范围

> 口径：只记录功能、状态与实现依据。状态两态——**已有** = 代码已实现且有测试覆盖；
> **待开发** = 已确定要做、还没做。基础架构见 [`ARCHITECTURE.md`](ARCHITECTURE.md)，
> 排期见 [`../ROADMAP.md`](../ROADMAP.md)，版本变化见 [`CHANGELOG.md`](CHANGELOG.md)。

## 一、能力概述

- **导入并编辑**：PDF / Word(.docx) / HTML 打开后转换为同目录同名的 `.md`，直接在其中编辑。
- **Markdown 编辑**：所见即所得（打完标记当场渲染）、中文排版、长文性能、多标签、大纲、查找替换、整篇源码模式。
- **项目组织**：以 `.git` 为依据向上探测项目根（`project.md` 退成可选补充），图片递归查找、`[[wiki]]` 互链与反链、内存索引 + `Ctrl+P` 快速打开、改名保引用、按项目恢复现场。
- **多形态导出**：单篇 HTML / Word / PDF；整书 HTML / Word / PDF / EPUB / 静态网站。

数据契约：磁盘 `.md` 是唯一权威源；笔记目录不写缓存或私有格式（唯一例外是可选的 `project.md`）；
核心编辑不依赖账号与网络，只有检查更新与下载远程图片才联网。

---

## 二、功能全表

### A. 写作与编辑

| 功能 | 状态 | 说明 / 依据 |
| --- | --- | --- |
| 标准 Markdown（标题/粗斜体/列表/嵌套任务/引用/表格/代码/链接/引用式链接/裸地址/脚注/分割线） | 已有 | `inline.rs`，原地读写 `.md` |
| 表格编辑（`Ctrl+Shift+T` 插入、`Tab` / `Shift+Tab` 跳格且末格补行、菜单增删行列） | 已有 | `table.rs` 改 TSV，`editor.rs::table_tab` / `table_edit` |
| 表格显示层列宽（拖动、双击按内容自适应，不写进 `.md`） | 已有 | `layout.rs::layout_block_table` + `draw.rs` 命中测试 |
| 正文右键菜单（照 Typora：剪切/复制/粘贴 + 复制粘贴为 ▸、加粗/斜体/行内代码/链接、引用/无序/有序/任务列表、段落 ▸ 正文与标题 1–6、插入 ▸ 表格/代码块/分隔线/图片；表格内换成行列增删） | 已有 | `ctxmenu.rs`、`main.rs::on_right_click` |
| 块级格式切换（`Ctrl+Shift+Q` 引用、`Ctrl+Shift+U` 无序、`Ctrl+Shift+O` 有序、`Ctrl+Shift+X` 任务、`Ctrl+Shift+K` 代码块、`Ctrl+Shift+D` 分隔线，同类型再按回正文） | 已有 | `editor.rs::set_kind` / `insert_code_block` / `insert_divider` |
| 行间数学公式、行内公式 `$…$`、Mermaid 九种图（flowchart/时序/类/状态/ER/甘特/思维导图/旅程/饼图） | 已有 | `math.rs` / `mermaid/` |
| 提示块 `> [!note]` / `[!tip]` / `[!warning]` / `[!caution]` / `[!important]`（正文写后续引用块） | 已有 | `model.rs::CalloutKind`、`inline.rs` 解析、`draw.rs` 渲染 |
| 块级图片、行内图片、代码块折叠与语法着色（折叠集按文档落盘，重开保持） | 已有 | 17 种语言，`highlight.rs`；`folds.rs` |
| 中文行首禁则、UTF-8/UTF-16/字素簇三套偏移量、IME 组合 | 已有 | `offsets.rs`，输入不跳光标 |
| 中文行尾禁则、标点挤压、中西文自动间距（盘古之白） | 已有 | `layout.rs`：`PUNCT_SQUEEZE = 0.25`、行尾禁字表、`cjk_space` |
| 撤销输入合并（同块 + 落点相接 + 600ms 窗口），撤销栈上限 512 | 已有 | `editor.rs::push_text_undo_merged` |
| 查找 / 查找替换（单篇，`Ctrl+F` / `Ctrl+H`，Tab 切换、`Ctrl+Enter` 全部替换，面板 `Aa` 切大小写、↑↓ 前后跳） | 已有 | `editor.rs::find_hits` / `replace_all_with` + `render.rs` 浮层 |
| 字数统计（本篇 / 项目总字数） | 已有 | `status.rs::word_summary`，项目口径向下扫全库 md |
| 状态栏章节与阅读时长 | 已有 | `Editor::heading_at` + `status::location`（300 字/分钟） |
| 命令面板（`Ctrl+Shift+P`） | 已有 | `command.rs` 直接读 `keymap::BINDS`，输入即筛、↑↓ 选、回车派发 |
| 斜杠命令 | 已有 | 空段落敲 `/` 打开同一个命令面板，`/` 不落进文档 |
| Smart Tab | 已有 | 光标在一对括号/引号中间时 Tab 跳出，不插四个空格（`Editor::smart_tab`） |
| 多标签（可拖拽重排、中键关闭、标签条贴标题栏右侧） | 已有 | `tab.rs`、`main.rs::move_tab`、`render.rs` |
| 整篇源码模式（`Ctrl+/`，回车续列表/引用前缀） | 已有 | `Editor::from_source` + `source_continue_prefix` |
| 编辑即渲染：停手 400ms 或换块时重解析光标块（`**粗体**`、段首 `# ` 当场生效） | 已有 | `editor.rs::settle_idle` / `settle_block` |
| 项目级查找替换（`Ctrl+Shift+H`，跨文件分组预览、逐文件/逐处勾选、先备份再写） | 已有 | `project_replace.rs`、`projfind.rs`，面板在 `render.rs` |
| 剪贴板语义（复制同时写 Markdown 与 `CF_HTML`、智能粘贴 HTML→Markdown、粘贴为纯文本、复制为 Markdown/HTML） | 已有 | `clipboard.rs`（Win32 一次开剪贴板写两种格式）+ `editor.rs::copy_markdown/copy_html` |
| 图片粘贴（截图直接粘，落 `<文档名>.assets/`，BMP 转 PNG） | 已有 | `main.rs::paste_image` |
| 格式快捷键（斜体 / 行内代码 / 删除线 / 链接 / 一至六级标题 / 正文 / 标题升降级 / 清除格式） | 已有 | `editor.rs::set_heading`、`shift_heading`、`clear_style`、`wrap_with`、`link_selection` |
| 选区语义（选词 / 选行 / 选同样式段 / 选整段 / 整段上下移动） | 已有 | `editor.rs::select_word`、`select_line`、`select_style_range`、`select_paragraph`、`move_block` |
| 自动配对（括号与引号补右符、跳过闭合、包裹选区、退格删空对；IME 组合中不触发） | 已有 | `editor.rs::typed`、`pair_backspace` |
| 专注 / 打字机 / 禅模式 + 全屏（状态写 `ui.txt`） | 已有 | `draw.rs` 淡化层、`main.rs::center_caret`、`render.rs` 收 chrome |
| 只读模式（`Ctrl+Shift+Y`，改内容入口在模型层统一拒，光标/选择/复制照常，状态栏挂锁角标） | 已有 | `Editor::read_only`，三十多个编辑入口统一守卫；不跨标签、不落盘 |
| 转换 ▸（全半角 / 大小写 / 去多余空格 / 行排序 / 行倒序） | 已有 | `core::transform` 纯函数，`Editor::transform_selection` 逐块替换，菜单「转换 ▸」 |
| 与磁盘对照（外部改过文件时两栏看差异，可一键按磁盘重载，重载前存历史快照） | 已有 | `core::diff::side_by_side` + `app/disk_diff.rs`，菜单「文件 ▸ 与磁盘对照」 |
| 发布前检查（断链 / 缺图 / 空章节，点行跳到对应章节） | 已有 | `export/check.rs` + `app/book_check.rs` |
| 未引用图片回收（只移到 `.trash/` 并记 `index.tsv`，撤销上一批跨会话可回放） | 已有 | `core::assets` + `app/assets_gc.rs` |
| 链接预览（光标停在链接上，状态栏给目标 + 摘要：域名 / md 前两行 / 目录项数 / 图片尺寸） | 已有 | `app/link_preview.rs`，按 href 缓存 |
| Mermaid `mindmap` / `journey`、公式 `\substack` 与上下标错位 | 已有 | `mermaid/mindmap.rs`、`mermaid/journey.rs`、`math.rs` |
| 标题自动编号（`Ctrl+Shift+J`，`1` / `1.1` / `1.1.1`，跳级补 0） | 已有 | `numbering.rs` 纯显示层，`Metrics::heading_gutter` 占位，`.md` 不动 |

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
| 导出 HTML（单篇 / 整书） | 已有 | `export/mod.rs`，`Ctrl+Shift+E` |
| 导出 Word `.docx`（单篇 / 整书） | 已有 | `export/docx.rs`（自带 OOXML 写入，无外部依赖） |
| 导出 PDF（单篇 / 整书） | 已有 | `export/print.rs` 生成 HTML 后调系统 Edge/Chrome headless 打印；`MARKDOCS_BROWSER` 可指定 |
| 生成 EPUB 电子书 | 已有 | `export/epub.rs`：spine + manifest + 图片打包 + nav |
| EPUB 出包自检（结构 / 清单 / 站内引用 / XHTML 良构） | 已有 | `export/epub_check.rs`，结果进「发布前检查」清单；不替代官方 epubcheck |
| 打印版式：纸张、页边距、页眉页脚（`page-size` / `page-margin` / `page-header` / `page-footer`） | 已有 | `export/print.rs::page_css`，占位符 `{title}` `{chapter}` `{page}` `{pages}`；页边盒与页码走 CSS 分页特性 |
| 封面页与目录页（各三套内置版式：`cover-style` / `toc-style`） | 已有 | `export/print.rs::cover_page` / `toc_page`，非法值回落 classic / plain |
| 生成静态网站（目录页 + 章节页 + 图片 + 站内互链） | 已有 | `export/site.rs`，`index.html + chapters/ + assets/` |
| 静态站站内搜索（标题 + 正文分词倒排，纯前端） | 已有 | `export/site.rs::search_index` / `SEARCH_JS`，产出 `search-index.js` + `search.js` |
| 导出菜单按「当前文档 / 整个项目」两套 | 已有 | 当前文档 HTML/Word/PDF，整书 HTML/Word/PDF/EPUB/静态网站 |
| 相对 `.md` 链接随产物改写 | 已有 | `export/mod.rs::MdLink`：站点/EPUB 指到对应章节页，单文件降级为纯文字，非本书章节原样保留 |

所有导出物共用同一批 `.md` 与项目清单，不改写源文件，可反复生成。

### D. 窗口、设置与分发

| 功能 | 状态 | 说明 / 依据 |
| --- | --- | --- |
| 经典三组菜单（文件 / 编辑 / 视图，导出在文件的子菜单里） | 已有 | `menu.rs` |
| 左侧栏：项目树与大纲同一栏两个标签，可收起；开合状态落盘 | 已有 | `render.rs`、`nav.rs`、`outline.rs`、`persist.rs` |
| 状态栏（本篇/项目字数、保存状态、查找提示） | 已有 | `status.rs` |
| 设置窗（通用 / 快捷键 / 关于）：独立窗口，标题栏 ⚙ 与 `Ctrl+,` 打开 | 已有 | `settings.rs` |
| 界面语言下拉（中文 / English + `langs/*.jsonc` 第三方语言） | 已有 | `combo.rs` + `i18n.rs`，设置窗通用页 |
| 快捷键自定义（单键，无备选键；落 `%APPDATA%\MarkDocs\keymap.txt`） | 已有 | `keymap.rs` + 设置窗快捷键页 |
| 主题（明 / 暗 / 跟随系统 + 主题文件） | 已有 | `theme.rs`、`theme_file.rs`；样式是三选一下拉 |
| 「关于」页：身份卡 + 仓库行 + 软件更新卡（更新源下拉、状态行、进度条）+ 更新日志卡 | 已有 | `settings.rs`、`update.rs`、`changelog.rs` |
| 设置窗开窗不露空窗期（DWM cloak → 首帧 → 摘除并激活） | 已有 | `window_chrome.rs::set_cloaked` |
| `.md` 关联注册（`--register` / `--unregister` / `--take-over`，无设置页） | 已有 | `assoc.rs` |
| 崩溃草稿（脏内容写 `%APPDATA%\MarkDocs\drafts`，保存成功即删） | 已有 | `drafts.rs` |
| 外部改动冲突提示（保存前比 mtime，提示「再按一次覆盖」） | 已有 | `main.rs::save`，不做自动合并 |
| 保存失败明确报错（只读 / 磁盘满 / 路径失效） | 已有 | `写入失败：…` 落到状态栏 |
| 自动保存（停手 1.5 秒写回；外部冲突与写盘失败分别提示；与手动保存共用 `write_disk`） | 已有 | `main.rs::maybe_autosave` / `write_disk` |
| 大文件（等长替换走区间写、尾段延伸只写改动段，后台保存可重试；打开门限 20 MB 提示 / 120 MB 拒绝） | 已有 | `store.rs` 区间写 + `main.rs` 打开门限 |
| 历史版本（每次保存留快照，`%APPDATA%\MarkDocs\history`，分级保留；预览态暂停自动保存，`Ctrl+S` 写回、`Esc` 放弃；面板内可与当前内容两栏对照） | 已有 | `history.rs` + `disk_diff.rs` + 文件菜单「历史版本…」 |
| 未链接的提及（别处提到本文名字但没写成 `[[双链]]`，列在反链面板底部） | 已有 | `core::index::unlinked_mentions` + `palette.rs` |
| 查找开关（区分大小写 / 整词 / 正则，正则替换可用 `$1` 组引用） | 已有 | `core::editor::FindOpts` + 查找面板「词」「.*」 |
| 绿色版包（Windows zip / Linux tar.gz / macOS .app tar.gz，六平台） | 已有 | `.github/workflows/release.yml` |
| 窗口默认 1100×720，与 DbGlass 一致 | 已有 | `main.rs` |
| 窗口几何持久化：大小 / 位置 / 最大化写盘 `ui.txt`，启动按当前显示器可见区校验后恢复 | 已有 | `persist.rs::startup_window_bounds` |
| 对话框：关窗确认、改名、最近打开、代码块语言、导出、关于均由 `Root` 托管 | 已有 | `dialogs.rs`；状态真源在 `MarkDocs`，每帧 `sync_dialog` 对齐 |

---

## 三、待开发

| 能力 | 说明 |
| --- | --- |
| 外围组件迁 kit | 侧栏树、标签条、菜单改用 kit 组件（P3） |
| 块上下「+」插空行、段落抓手 | 纯视图入口，与按块类型变化的右键菜单互补（0.4.x） |
| 大纲折叠、拖动整节搬家 | 折叠走渲染分支，拖动按标题区间搬块（0.4.x） |
| 关系图谱、可编辑属性面板、标签分类 | 待评估 |
| 账号、云同步、多人协作、插件运行时 | 待评估 |
| 右侧属性面板、分屏 / 多栏、minimap、多工作区 | 待评估 |
| Canvas 白板、手绘、AI 写作、自动格式化 / lint | 待评估 |
| 代码语言扩展、导入保真增强 | 待评估 |
| 章节拖拽排序（大纲拖动整节） | 已排 0.4.x，见上 |

---

## 四、实现检查项

1. 是否改写用户未编辑的 `.md` 字节？—— 否：未编辑块带 `source`，序列化原样写回。
2. 笔记目录是否出现缓存、配置或私有文件？—— 否：草稿、索引、`ui.txt`、`session.txt` 全在 `%APPDATA%\MarkDocs`。
3. 关键路径是否等待后台索引？—— 否。
4. 索引是否可删可重建？—— 是（`%APPDATA%\MarkDocs\index\` 整目录删掉即重建）。
5. 导出与发布物是否可重复生成且不改源？—— 是。
6. 性能是否可复现、退化能否被发现？—— 是：`cargo run -p markdocs-core --release --example latency`，CI 跑 `--gate`（见 `docs/BENCHMARK.md`）。
7. UI 层改动的验证口径？—— 按 `docs/UI_REGRESSION.md` 走：单测覆盖的部分不再手点，其余逐项手测。
