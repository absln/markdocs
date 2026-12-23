# MarkDocs 路线图

> **已归档（2026-12-23）**：路线图里的批次已全部收尾，现行进度看 `FEATURE_SCOPE.md` 第四节。

目标：把 MarkDocs 从「验证可行性的原型」推到「能每天用的 Typora 替代品」。
判断标准不是功能数量，而是：**打开一篇真实的长文档、写两小时、不别扭**。

## 0.1.0 交付了什么（2026-12-18 收尾）

一句话：**P0–P6 全部落地**，从"能打开一篇 md"走到"能当默认编辑器、能整书出成品"。

| 块 | 内容 | 验收 |
| --- | --- | --- |
| 编辑内核 | 文档模型、三套偏移量、段落级排版缓存、增量排版、撤销栈、IME 组合态 | core 231 项单测 |
| 中文排版 | 避头尾、中西文间距（0.16em）、收尾标点挤压（0.25em） | `demo-pangu*.md` / `demo-punct.md` 开关对拍 |
| 结构语法 | 标题 / 列表 / 嵌套列表 / 任务列表 / 表格 / 引用 / 脚注 / 行内公式 / Mermaid | 各 `demo-*.md` + 截图 |
| 文档工程 | 项目根 `project.md`、索引、`Ctrl+P` 快速打开、双链、反链、改名保引用 | `D:\dev\mdwiki-demo` 端到端 |
| 视图 | 多标签（可拖拽）、大纲（跟随 + 过滤）、项目文件树、明暗主题、状态栏字数 | `MARKDOCS_*` 钩子截图 |
| 导入导出 | docx / PDF / HTML → Markdown；HTML / Word / EPUB / 静态站 / 打印版 / 整书 | `examples/export_demo` 真文件校验 |
| 分发 | 单实例、文件关联（含 UserChoice 检测与 `--take-over`）、`package.ps1` 出绿色包 | 12.3 MB exe / 5.5 MB zip |

未做的（有意冻结）见文末「明确冻结」；已知缺口逐条列在 [README 的"已知缺口"](README.md#已知缺口)。

## 现状（已完成）

| 能力 | 实现位置 | 验收 |
| --- | --- | --- |
| 文档模型 / Markdown 原地读写 | `core/model.rs`、`core/inline.rs` | 52 项单测 + `roundtrip` 逐行 diff |
| 段落级排版缓存 + Fenwick 前缀高度 | `core/layout.rs` | 100 万字基准：输入 P50 0.0026 ms |
| 三套偏移量（UTF-8/UTF-16/字素簇） | `core/offsets.rs` | 单测覆盖组合符、emoji、旗帜 |
| 光标处语法显形、代码块着色、块级/行内图片、行内链接 | `app/main.rs` | 截图 + `demo*.md` |
| 标题粗体、折行不缩进、图片按 DPI 折算、上下键按列穿行 | `core/layout.rs`、`app/main.rs` | 单测 + 截图 |
| 文件：打开 / 保存 / 另存为 / 关窗确认 | `app/main.rs` | 截图 + `WM_CLOSE` 验证 |
| 查找 `Ctrl+F`、列表语义、撤销合并、缩进、智能 Home/End | `core/editor.rs`、`app/main.rs` | 62 项单测 + `markdocs-find.png` |
| 任务列表 `- [ ]` / `- [x]` | `core/model.rs`、`core/inline.rs`、`core/editor.rs`、`app/main.rs` | 单测 + `markdocs-tasks.png` |
| 表格（可编辑） | `core/model.rs`、`core/inline.rs`、`core/layout.rs`、`core/editor.rs`、`app/main.rs` | 8 项单测 + `markdocs-table.png`、`markdocs-table-inline.png`、`markdocs-table-edit.png` |
| 引用式链接 / 裸地址、大纲侧栏、脚注、缩进代码块 | `core/*`、`app/main.rs` | 88 项单测 + `markdocs-links-ref.png`、`markdocs-outline.png`、`markdocs-footnotes.png`、`markdocs-code-indent.png` |
| 明暗主题、最近打开 + 拖拽打开 | `app/main.rs` | 4 项 app 单测 + `markdocs-dark.png`、`markdocs-recent.png` |
| 多标签 | `app/main.rs` | `markdocs-tabs.png` + `MARKDOCS_TABS/ACTIVE/CLOSE` 钩子逐条验 |
| 导出 HTML / Word / EPUB / 静态站 / 打印版 | `core/export/` | 12 项单测 + `markdocs-export.html`、`markdocs-export-browser.png` |
| 字号可调 + 主题/字号持久化 | `core/layout.rs`、`app/main.rs` | 单测（缓存重建 + ui.txt 往返）+ `markdocs-font.png` |
| 代码块语言标签条 + 折叠 | `core/model.rs`、`core/layout.rs`、`core/editor.rs`、`app/main.rs` | 5 项单测 + `markdocs-code-fold.png`、`markdocs-code-lang.png` |
| 行间公式（自研盒模型） | `core/math.rs`、`core/inline.rs`、`core/layout.rs`、`core/export/`、`app/main.rs` | 9 项单测 + `markdocs-math.png`、`markdocs-math-dark.png` |
| Mermaid 流程图（自研分层布局） | `core/mermaid.rs`、`core/layout.rs`、`app/main.rs` | 10 项单测 + `markdocs-mermaid.png`、`markdocs-mermaid-lr.png`、`markdocs-mermaid-dark.png` |
| 打开 Word / PDF / HTML（转 Markdown） | `core/import.rs`、`app/main.rs` | 8 项单测 + `markdocs-import-docx.png`、`markdocs-import-html.png`、`markdocs-import-pdf.png` |
| 中文输入法组合态（拼音占位、下划线、Esc 取消） | `core/editor.rs`、`app/main.rs` | 2 项单测 + `markdocs-ime.png`、`markdocs-ime-esc.png` |
| 列表嵌套缩进（层级进模型、Tab 改层级、写回保留） | `core/model.rs`、`core/inline.rs`、`core/layout.rs`、`core/editor.rs`、`app/main.rs` | 7 项单测 + `markdocs-nested.png`、`markdocs-nested-tasks.png` |
| 增量排版（首屏 + 每帧 1 ms 补齐，改宽度不再全排） | `core/layout.rs`、`core/editor.rs`、`app/main.rs` | 4 项单测 + `bench` 对比 + `markdocs-bigfile.png`、`markdocs-bigfile-goto.png` |

按「用户每天都会用到」→「偶尔用到」排序。每项都写清落点，避免又变成纸上分析。

### P0 · 已落地（原估 8–10 人日）

1. ~~**查找 `Ctrl+F`**~~ ✅ 采用「复用 `EntityInputHandler`」而不是另开 `key_char` 分支：
   `replace_text_in_range` 里先判 `search_open`，查询串就地拼接，命中由 `Editor::find_all` 给出，
   绘制复用选区 quad 循环（淡黄 / 当前橙色），状态栏报 `命中 1/4`。踩到并修掉的坑：多字节文本里命中位置按字节 +1 会 panic。
   未做：反向查找、替换、区分大小写开关。
2. ~~**列表与引用的编辑语义**~~ ✅ 回车延续 `- ` / `1. `（编号 +1）/ `> `，空条目回车退出成段落；标题回车后接段落；代码块里回车只插换行。
3. ~~**撤销粒度收敛**~~ ✅ `last_edit` + 600ms 时间窗 + 位置相接；插入按落点、退格按起点对齐。回车/切块立即断开。
4. ~~**智能 Home / End**~~ ✅ 先折行两端，再按一次到段落两端。
5. ~~**中文 IME 收尾**~~ ✅ 组合串存 `Editor.composition`，不进文档、不进撤销、不写盘；显示上它是 `BlockRef.ime` + `Seg.ime` 的**真排版片段**（后文被推开，而不是叠在字上），正文色 + 强调色下划线、光标贴串尾；`caret_ghost()` 在组合期间照旧给标记占位，上屏瞬间整行不跳；`Esc` 只取消拼音、不关查找；`bounds_for_range` 改成光标左沿 2px（候选窗跟随）。
   未做：组合串不参与折行（超长拼音会向右溢出）、候选窗位置有一帧延迟（用上一帧 prepaint 的光标矩形）。

### P1 · 结构类语法（约 12–15 人日）

6. **表格（已完成）** ✅ 解析 / 原样写回 / 二维布局 / 渲染 / 单元格内编辑：
   `BlockKind::Table` 的 `text` 存 TSV（`\t` 分格、`\n` 分行），网格只是视图——光标、选区、撤销全部复用正文那一套；`TableLayout::cell_at` / `caret_in_cell` / `byte_at` 负责一维字节与二维位置的双向换算，`Tab` 插 `\t`、`Enter` 插 `\n`、块首退格不合并。
   还没做：单元格内行内样式（`**粗体**` 照原样显示）、单元格折行、单元格内 `⇥` 跳格后自动补行、跨单元格选区的逐行高亮。

7. ~~**任务列表 `- [ ]` / `- [x]`**~~ ✅ `BlockKind::Task(bool)`，勾选框由绘图层画、坐标矩形每帧记进 `task_boxes` 供点击命中；翻转只改 kind 一位，撤销复用 `Undo::Structure`；已完成整行灰掉。未做：拖动重排；**多级嵌套的缩进已支持**（见 P3 末尾「列表嵌套缩进」）。

8. ~~**引用式链接与自动链接**~~ ✅ `InlineLink` 多了 `kind`（`Inline` / `Reference(标签)` / `Bare`），序列化按原写法吐回；`collect_defs` 先扫全篇定义（标签小写），解析时 `[文字][标签]` 才认得出来，查不到的原样留文字；裸地址在词首起算、吃到空白或中文标点为止。定义行是 `BlockKind::LinkDef`：高度 0、不绘制、原文留 `source` 一字节不差写回，写回时两侧不补空行。顺带修掉一个老 bug：`build_runs` 只在「当前位置正好是链接起点」时才切 run，普通段落整段被吞，链接永远不会染色（界面表现为黑字、不报错）。
   未做：地址里的 `"标题"` 部分、`mailto:` / `www.` 识别、定义行本身的编辑（目前只能在源码其它编辑器里改）。

9. ~~**脚注**~~ ✅ `[^1]` 在正文里换成 Unicode 上标字符（`¹`），标签存 `Block.footnotes: Vec<(起, 止, 标签)>`；`[^1]: 说明` 成 `BlockKind::FootnoteDef` 块，正文可编辑、`source` 保留原始行，界面上以「灰色上标标签 + 正文」呈现（和 Typora 文末脚注区一致）；上标用链接蓝、`Ctrl+点击` 跳到定义块（`jump_to_footnote`）。
   未做：反向跳回、脚注区自动按引用顺序重编号、脚注区的分隔线、在文末自动生成缺失的定义。
10. ~~**分隔线 / 缩进代码块**~~ ✅ `---` / `***` 早已支持；四空格缩进的连续行现在合成为一个 `CodeFence(None)`（正文剥 4 空格、`source` 留原样，写回一字节不变），只在「前块为空行/文档开头」且首行不像列表项时成立，避免吃掉嵌套列表。顺手修掉围栏代码块写回丢收尾反引号的老 bug。

### P2 · 视图与工程（约 10 人日）

11. ~~**大纲侧栏**~~ ✅ 左侧 220px 抽屉（`Ctrl+Shift+O` 开关），只列标题、按级别缩进与字号；点一行跳到那块并把块顶滚到视口顶。全在 app 层：侧栏开着时正文可用宽度减 220 并重新居中，排版缓存靠 `set_max_width` 自动失效；命中用固定行高直接算（`outline_row_index` 有单测），不存状态。
    未做：侧栏自己滚动、折叠子树、按关键词过滤、拖拽重排章节。
12. ~~**主题 + 字号 + 持久化**~~ ✅ 配色收进 `Theme`（26 个字段，`LIGHT` / `DARK` 两张常量表），渲染统一走 `th()` 取色，`Ctrl+T` 翻转全局 `AtomicBool` 即刻换肤。字号 `Ctrl+=` / `Ctrl+-` / `Ctrl+0` 在 12–32px 间调，走全局 `FONT_PX`（字宽按 `fs()/17` 线性缩放，不重新 shape）+ `LayoutCache::set_font_size` 清缓存重建高度表，**所有标签页一起重排**。主题与字号写进 `%APPDATA%\MarkDocs\ui.txt`，启动恢复。
    未做：按块类型分别设字号（标题/代码各自比例是写死的 `Metrics::scale_for`）、Ctrl+滚轮缩放。
13. ~~**最近打开 + 拖拽打开**~~ ✅ 列表存 `%APPDATA%\MarkDocs\recent.txt`（一行一个绝对路径、最多 8 条、去重挪到最前、读入时丢掉已删文件）；不带文件启动且表非空就弹浮层（`Ctrl+Shift+R` 开关，点一行打开、点空白收起）；`on_drop::<ExternalPaths>` 收资源管理器拖进来的文件。三条入口共用 `open_path`，脏文档统一先拦。写盘用纯文本行而不是 JSON：没有 serde，手写转义一旦出错整张表就废。
    未做：列表项右键删除、置顶、按项目分组；拖进来多选只取第一个。
14. ~~**多标签**~~ ✅ `tabs: Vec<Option<Doc>>` + 活动格存 `None`：切换标签用 `mem::replace` 把活动状态搬回旧格子、把目标格子搬出来，**零 clone**，`Editor` 与全部编辑代码一行未改。`Ctrl+N` / `Ctrl+W` / `Ctrl+Tab` / `Ctrl+Shift+Tab`；标签栏两个以上才出现，活动标签顶部压强调色；关窗确认改成 `any_dirty()`，「保存并关闭」会把所有有路径的脏标签一起写回。
    未做：标签上的关闭按钮、拖拽重排、拆分窗口、把标签状态持久化到下次启动。
15. ~~**导出 HTML**~~ ✅ `crates/core/src/export/`（原 `export.rs`）：`to_html` / `body_html` 直接由模型翻译成 HTML（不转回 Markdown 再二次解析），行内样式、链接、图片、脚注引用、表格对齐、任务勾选、列表合并全部覆盖，正文 `<script>` 一律转义；自带一套含 `prefers-color-scheme: dark` 的单文件样式，`Ctrl+Shift+E` 导出。表格单元格在导出时就地跑一遍行内解析，否则会留原始标记。顺手修掉 `Editor::from_markdown` 漏拷 `footnotes` 的 bug。
    未做：PDF（走系统打印或引 pdfium）、图片内联成 base64、导出时把相对图片路径改写成绝对路径。

### P3 · 高级排版（按需）

16. ~~**代码块语言选择与折叠**~~ ✅ 代码块顶上多一条头部条（`ParaLayout.header`，计入块高）：左边语言名、右边折叠角标。点语言名弹 17 种语言的菜单，点头部折叠。语言名单独存 `Block.fence_info`（`Lang` 只有 5 档，`json`/`sql` 会落在 Other，靠它才写回得去）；折叠只改排版不改模型（`LayoutCache.folded` 按 `Block.id`，折叠块 `layout_block_folded` 只返回头部高度），所以折叠/展开零文本改动、不影响写回；`set_caret` 进折叠块自动展开，光标在块里时拒绝折叠。
    未做：超过 N 行自动折叠、折叠集持久化到文件、按语言分组的自定义列表。
17. ~~**数学公式**~~ ✅ **没走「`latex` → SVG → 图片」那条路**：引一个 LaTeX 引擎加一个 SVG 光栅化器，为了几十个符号要背上几万行 C/C++，和这个项目「零依赖、能单测」的底色相反。改成自己在 `crates/core/src/math.rs` 里写：手写解析器 → `MExpr` 语法树 → TeX 盒子模型（`MBox`）→ 一串绘制项（字形 + 规则线），视图层只把字形 `shape_line` 上去、把横线铺成矩形。所以公式是**真文字**，跟着主题变色、跟着字号缩放、能选中（进块即显源码），也不需要图片缓存。
    支持：`\frac`、`\sqrt[n]{}`、`\sum`/`\prod`/`\int`/`\oint`/`\lim` 上下限、上下标、希腊字母、常用关系符与运算符（自动加两侧气口）、`\sin` 等函数名正体、`\text{}`、`\,` `\;` `\!` `\quad` `\qquad`、`\left`/`\right`；认不出的命令按字面画，不吞字。踩到的坑：`arg()` 若用 `atom()` 解析参数，`x_i^2` 里 `i` 会把 `^2` 抢走变成嵌套——拆出 `naked()`（不带后缀）才对；根号的 `√` 字形墨迹顶不到 em 框顶，得按比例下移才和横线接上。
    未做：`\begin{aligned}` 等环境、`\hat{}`/`\bar{}`/`\vec{}` 重音、`\left(\frac{a}{b}\right)` 的括号自动长高、导出 HTML 里的公式渲染（只写成 `<div class="math">\[…\]</div>`，要页面自己挂 MathJax）。行内 `$…$` 已在 #23 落地。
18. ~~**Mermaid 图**~~ ✅ 也没有走「外部进程渲染成图片」——`mmdc` 要拖一整个 Node + Chromium，本机还未必装得上，装上了也不该让打开文档依赖它。改成在 `crates/core/src/mermaid.rs` 里自己解析 + 自己分层：最长路径定层、层内居中、`BT`/`RL` 用层序反转（不镜像坐标）、边走正交折线且**中间层有节点挡路时绕到那一摞外侧**、标签贴「离目标最近的长段」中点。渲染成图的前提是解析得动，解析失败就照原样显示代码，所以写错语法不会丢内容。
    视图层的坑：`paint_path` 只能在 paint 阶段调（prepaint 里调直接 panic），`Path` 得先在 prepaint 里 build 好存进 `PrepaintState.paths`。
    未做：`sequenceDiagram` / `classDiagram` / `gantt` / `pie` 等其它图种、`subgraph` 分组、`classDef` 配色、超宽图缩放、导出 HTML 里把图带上。
19. ~~**增量解析**~~ ✅ 落地成「**排版**增量」而不是 parse 缓存——解析本身（100 万字 25 ms 里占一半）没重复劳动，真正白干的是打开时把四万多块**全排一遍**：
    `LayoutCache` 多了一张排队表（`pending` + 游标），`LAZY_LAYOUT_BLOCKS = 2000` 以上的文档打开时只 `warm_until(三屏)`，其余交给视图层每帧 `Editor::warm(WARM_BUDGET_US = 1 ms)` 补齐；`set_max_width` / `set_font_size` 也改成「整篇标脏 + 入队」，不再同步重排。
    两个非显然的点：① 判据用「整篇过期」标志而不是清空 `cache`——四万多个 `Arc<ParaLayout>` 一次性 drop 要 10 ms，清缓存本身比排版还贵；② 跳转前必须 `ensure_laid_out(块号)` 把上方补齐，否则未排块高度是 0，「跳到末尾」会算成「跳到开头」。
    实测（100 万字 / 46792 块）：打开 48.26 → **25.05 ms**，拖窗口一帧 10.5 → **0.03 ms**，补齐全文 21 帧 × 1 ms；单字符输入、滚动维持原速。
    未做：解析结果跨**进程**缓存（#28 只在进程内做了，重启后第一次打开仍是完整解析），以及「估算高度」让滚动条一开始就是最终长度——后者会引入滚动跳动，暂时不做。

20. ~~**打开 Word / PDF / HTML**~~ ✅ 用户直接要的：`Ctrl+O` 或拖进来打开 `.docx` / `.pdf` / `.html`，自动转 Markdown，`Ctrl+S` 落成同目录同名的 `.md`（`报告.docx` → `报告.md`）。
    转换全在 `crates/core/src/import.rs`（纯函数 + 8 项单测，读文件由视图层做）：docx 自己解 zip 扫 `word/document.xml`，`w:pStyle` 认标题、run 级 `w:b`/`w:i` 按「已开着哪些」同步写标记、`numbering.xml` 的 `numFmt` 区分项目符号与有序编号、`w:tbl` 出 GFM 表、`a:blip` 顺 rels 把图片抽到 `<名字>.assets/`；PDF 只取文本层，按形态猜段落与标题、`•` 换 `- `；HTML 自己切标签做块级/行内映射与实体还原。
    踩到的坑：`parse_attrs` 把属性名小写化，Word 的 `w:abstractNumId` / `r:embed` 全成小写后一个都查不到（编号全退化成无序、图片一张都抽不出来）；`<w:b/>` 是自闭合标签，不能靠结束标签关粗体，要按 run 复位；启动路径以前直接 `read_to_string`，二进制读不出就退回示例文档，按 Ctrl+S 会把示例文档写回原文件——改成与 `open_path` 共用 `load_source`。
    未做：`w:styles.xml` 的样式继承（默认字号/字体）、页眉页脚/批注/文本框、OMML 公式、脚注、中文编号格式（一律输出 `1. 2.`）、单元格内行内样式；PDF 无字号信息所以标题一律 `##`、表格拍平成行、粗斜体丢失；HTML 不跑 CSS（`display:none` 的内容也会被转出来）。

21. ~~**列表嵌套缩进**~~ ✅ `split_prefix` 里那句 `let _ = indent_len;` 终于接上了：行首每 2 空格算一级（`Tab` 算 2 空格，封顶 6 级），层数进 `Block::indent`。
    排版在 `layout_block_ex` 里把行起点、续行缩进、可排宽度一起按 `18px × 层数` 调整，所以末级正文会真的多折行；视图层用同一个 `NEST_STEP` 平移列表符号、有序编号和任务勾选框——两个常量分开写必然漂。
    关键判断：缩进是**排版属性**，不进文本。Markdown 文本里的空格留在 `source`、写回一字节不动，只有编辑过（`source` 已丢）的块才按 `indent` 重新长空格，`roundtrip` 跑 `demo-nested.md` 只报「插入的那一行」变化。
    `Tab`/`Shift+Tab` 在列表项上改层级（`Undo::Structure`，能一步步撤），正文段落没缩进时仍是插 4 空格——否则用户拿 Tab 排表格/代码就没路了。
    回车新建条目继承父项层级，空条目回车退出列表时层级归零，不然退出后留个缩进的普通段落，看着像没退。
    未做：引用不做嵌套（`> > x` 仍是一层）；`indent` 不写进 `ui.txt` 之外的状态（无需持久化——它是文档的一部分，靠 Markdown 里的空格表达）。

## 下一步（待排期）

下面这批是从「已知缺口」和产品侧反馈里收拢出来的，按**先修手感、再补语法、最后做分发**的顺序排。
每项都写清了落点文件和验收方式，接着往下推的时候不用再重新调研。

### P4 · 写作手感（优先，直接决定"愿不愿意每天开"）

**已在做 #22（表格单元格行内解析 + 折行）**：`parse_cell` 用 `inline::parse` 得到「纯文本 + 样式段」，`plain_to_src_map` 双指针对齐出 `src_of`（纯文本字节 → 源字节），`wrap_cell` 逐字折行，行高取该行最高格；列宽压缩从等比改成「水位法」，窄列不再被挤成两行。4 项单测（含「光标在折行点落在下一行行首」和「格内命中回到同一字节」），演示 `demo-table-rich.md` / 截图 `markdocs-table-inline.png`。

**已完成 #24（引用嵌套）与 #25（链接收尾）**：引用的层数复用 `Block::indent`，解析时把连续 `> ` 全剥掉、写回按 `indent + 1` 重新长；排版右移一级，视图层按层画竖线。裸地址扩到 `www.`（href 自动补 `https://`）与 `mailto:`，扫描函数改成返回三元组。演示 `demo-quote.md` / 截图 `markdocs-quote.png`。

**已完成 #26（大纲跟随滚动 + 过滤）与 #27（标签栏收尾）**：大纲高亮从「光标所在块」改成「视野顶部所在块」，标题多于视口时列表自动滚动；`Ctrl+Shift+L` 过滤标题。标签每格加 `×`（可关后台格）并支持拖拽重排。活动索引统一按「唯一那个 `None`」重新认领，关标签、拖标签都不会串位。演示 `demo-outline-long.md`，截图 `markdocs-outline-follow.png` / `markdocs-outline-filter.png` / `markdocs-tabs-close.png`。

**已完成 #23（行内公式）**：与行内图片同一套「对象替换字符」做法，`$…$` 进旁表、排版当不可拆对象参与行宽累计，行高按 asc+desc 涨（上限 2.4 倍）。演示 `demo-math-inline.md` / 截图 `markdocs-math-inline.png`。

**已完成 #28（解析缓存）与 #29（图片逐帧解码）**：`core/cache.rs` 按「路径 + 字节数 + mtime」缓存块树，百万字二次打开 31.33 → 8.93 ms；图片每帧只解一张、其余排队，首帧不再被大图拖住。基准 `examples/cachebench`。

**已完成 P5 #30–#33**：README 定位重写、release 单文件 exe（14.55 MB）、首启空白文档、状态栏「反馈」入口。#34 的两项留存指标只能靠真人试用，记为待办。

| # | 项 | 现状毛刺 | 落点 | 验收 |
| --- | --- | --- | --- | --- |
| 22 | ~~表格单元格内行内解析 + 折行~~ ✅ | 已完成：`parse_cell` 把格内源文本剥成「纯文本 + 样式段」，`src_of` 映射把纯文本字节对回源字节（光标、命中、撤销仍在源坐标上）；`wrap_cell` 逐字折行，行高取该行最高格，超宽不再截断。列宽压缩从等比改成「水位法」，窄列不再被挤成两行 | `core/layout.rs`、`app/main.rs` | 4 项单测 + `markdocs-table-inline.png` |
| 23 | ~~行内公式 `$…$`~~ ✅ | 已完成：`text` 里落 `U+FFFC`、源码进 `Block.inline_math`，偏移量/光标/撤销都不用第二套坐标；排版把公式宽高算进行宽累计，同 baseline 混排、放不下先断行，行高上限 2.4 倍行高；识别刻意保守（`$$`、`$ ` 开头、跨行、空内容、`\$` 全拒）。导出 HTML 时原样吐回 `$…$` | `core/model.rs`、`core/inline.rs`、`core/layout.rs`、`core/export.rs`、`app/main.rs` | 单测 `inline_math_roundtrips_and_follows_edits` / `inline_math_rejects_lookalikes` + `markdocs-math-inline.png` |
| 24 | ~~引用嵌套 `> >`~~ ✅ | 已完成：`Block::indent` 复用为「额外层数」，`quote_depth()` 数层、解析时把连续 `> ` 全剥干净，写回按 `indent + 1` 长 `> `；排版右移 `18px × 层数`，视图层按层画竖线（左缘对齐，右端停在正文左侧） | `core/inline.rs`、`core/editor.rs`、`core/layout.rs`、`app/main.rs` | 2 项单测 + `markdocs-quote.png` |
| 25 | ~~链接收尾：标题 / `mailto:` / `www.`~~ ✅ | 已完成 `www.`（href 补 `https://`）与 `mailto:`，扫描函数返回 `(显示文字, href, 消耗字节)`；`[a](url "标题")` 的标题仍不进模型（地址正确即可，标题只影响导出观感） | `core/inline.rs` | 单测 + `markdocs-quote.png` |
| 26 | ~~大纲侧栏跟随滚动 + 过滤~~ ✅ | 已完成：当前小节改看「视野顶部所在块」（`layout.block_at(scroll)` → `outline_active` 往前找最后一个标题），正文一滚高亮就跟着换；标题多到装不下时 `outline_follow` 把高亮行夹进视口、偏移存 `outline_scroll_rows`（绘制平移、点击把偏移加回 y）；`Ctrl+Shift+L` 进过滤输入态，只留标题含关键词的行（大小写不敏感）。折叠/级别开关仍未做 | `app/main.rs`（`outline_rows` / `outline_hit` / prepaint 段） | 单测 `outline_filter_follow_and_scroll` + `markdocs-outline-follow.png` / `markdocs-outline-filter.png` |
| 27 | ~~标签栏收尾~~ ✅ | 已完成：每个标签带 `×`（只关那一格，后台格脏就拦住；`stop_propagation` 免得顺手切标签），`on_drag` / `on_drop` 拖拽重排（`TabDrag` + `TabGhost` 预览，`Vec::remove` + `insert`）。拆窗按计划不做 | `app/main.rs`（标签栏绘制 + `close_tab_at` / `move_tab`） | `markdocs-tabs-close.png`；活动索引一律按「唯一那个 `None`」重算 |
| 28 | ~~长文档 parse 缓存~~ ✅ | 已完成：新 `core/cache.rs`，键是「路径 + 字节数 + mtime」（不算内容哈希——算全量哈希的代价和解析差不多，而保存后 mtime 必然变）；进程内 LRU 最多 8 份，`Editor::from_file` 命中就直接 `Document::from_blocks`（`next_id` 接到最大 id 之后）。实测百万字：31.33 ms → **8.93 ms** | `core/cache.rs`、`core/editor.rs`、`core/model.rs`（`Document::from_blocks`）、`app/main.rs`（`build_editor` 的 `cache_key`） | `examples/cachebench` + 2 项单测（LRU 淘汰顺序、文件身份变化导致失效） |
| 29 | ~~图片逐帧解码~~ ✅ | 已完成：`prepaint` 每帧只给 1 张解码额度（`IMAGE_DECODE_PER_FRAME`），放不下的进 `image_pending`，帧末清空并 `cx.notify()` 让下一帧继续。位置高度用文件头里的原始像素尺寸，和解码无关，所以不会跳版 | `app/main.rs`（`image_for` / `image_budget` / `image_pending`） | 无图文档与多图文档首帧开销一致；`markdocs-inline.png` 回归（3 图标 + 大图全部出齐） |

### P5 · 产品化与分发（技术能力已经够了，缺一个别人用得上的入口）

| # | 项 | 说明 | 验收 |
| --- | --- | --- | --- |
| 30 | ~~收敛定位~~ ✅ | README 开头已按「为中文写作打磨的、零依赖、秒开的 Markdown 编辑器」重写，技术验证退到后半段 | README 首屏三段内讲清"给谁、解决什么" |
| 31 | ~~绿色版单文件 exe~~ ✅ | `cargo build --release` 产物 `markdocs-app.exe` **14.55 MB**，无附带 DLL、不需要运行时；已在本机 release 版实跑验证（`markdocs-release.png`） | 拷到另一台干净 Windows 能直接双击打开 md |
| 32 | ~~首启体验~~ ✅ | 不带文件启动直接进空白文档（`MARKDOCS_SAMPLE=1` 才加载示例稿，`MARKDOCS_RECENT=1` 才弹最近浮层）；截图 `markdocs-blank-start.png` | 双击 exe 就能写第一个字，不用先做选择 |
| 33 | ~~一键反馈入口~~ ✅ | 状态栏右侧「反馈」，点了用 `cmd /C start mailto:` 拉起邮件草稿，主题带版本号；不做任何埋点、不上报数据 | 点一下能拉起邮件草稿 |
| 34 | 两个留存指标（人工记） | 「打开后有没有写第一个字」「有没有第二次打开」——不用埋点系统，先拿 3–5 个真人看行为 | 找人试用第一小时，记录卡点清单 |

### P6 · 当默认编辑器用（功能已经够多，卡在「系统不认识它」）

| # | 项 | 落点 | 验收 |
| --- | --- | --- | --- |
| 35 | ~~`.md` 文件关联 + 双击打开~~ ✅ | `app/main.rs`（`register_extension` / `unregister_extension`，写 HKCU + `assoc-backup.txt` 备份还原） | `--register` 后 `reg query` 指向本 exe；`--unregister` 后 `.md` 键回到未设置 |
| 36 | ~~单实例 + 参数转发~~ ✅ | `app/main.rs`（`INSTANCE_PORT` 回环 TCP + `INCOMING` 全局队列 + `render` 里 `defer_in` 消费 + 200 ms 叫醒轮询） | 连续启动两次只有一个进程，第二个文件进新标签（`session.txt` 出现两行） |
| 37 | ~~退出恢复上次标签~~ ✅ | `app/main.rs`（`session_save` / `session_load`，标签增删切换打开与启动各写一次） | 无参数启动后窗口标题回到上次的活动文件，标签数一致 |

第二批（未做）：发布工程化——版本号显示、`CHANGELOG`、`make-release.ps1` 出 zip（exe + README + 许可）、体积与启动耗时记录。第三批：#34 的真人试用只能由人推动。

### 明确冻结（做减法，不再投入）

这几条技术上还有空间，但边际收益低、维护成本高，**冻结在现状**：

- **Mermaid**：只保 flowchart。`sequenceDiagram` / `classDiagram` / `gantt` 不做，`subgraph`、`classDef` 不做；图宽超版心就这样溢出，不做缩放。
- **公式**：不追 KaTeX 全覆盖。行内 `$…$`（#23）已落地，因为它是写作高频；`\begin{aligned}` 环境、`\hat{}`/`\bar{}` 重音、`\left(` 自动长高都不做。
- **Word / PDF 导入**：一次性转换不是日常路径。`w:styles.xml` 样式继承、页眉页脚、OMML 公式不追。
- **代码块语言**：17 种够用。语法着色保持词法级，不引 tree-sitter。
- **导出**：HTML / Word / EPUB / 静态站 / 打印版都做了（0.1.0），但 PDF 仍走「系统打印成 PDF」，不自研排版引擎（真要做得引 pdfium，几 MB 换一个低频功能，不值）；封面、目录样式、epubcheck 外部校验不做。

## 工程债 / 风险清单

| 项 | 影响 | 处理 |
| --- | --- | --- |
| ~~`vendor/gpui` 是本地补丁~~ | 已解决：工具链升到 1.100.1 后 `std::mem::DropGuard` / `trim_prefix_suffix` 已稳定，删掉 `[patch.crates-io]` 与 `vendor/`，直接用 crates.io 官方 gpui 0.3.0 | 升级 GPUI 时看 `Element` trait 与 `paint` 签名、`EntityInputHandler` 的 `bounds_for_range` 是否变；GPUI 尚未稳定，非必要不追新 |
| `overflow_hidden` 对自绘 `Element` 不生效 | 正文超出可视区靠状态栏遮挡 | 已在 `paint` 前用 `bounds` 手动跳过不可见块，别再依赖父级裁剪 |
| `shape_line` 不能含 `\n` | 一行一段的切分逻辑必须严谨 | 保留现有 debug_assert 兜底 |
| 图片解码在 UI 线程 | 已按帧限量（#29），但一张超大图仍可能占十几毫秒 | 真要做后台线程得引 `AsyncApp` 那一套；当前用「每帧一张 + 占位高度不跳」换取实现简单，先不引线程 |
| 物理按键自动化不可靠 | `Ctrl+S` 只能靠 roundtrip 间接验证 | 关键路径都留 `MARKDOCS_*` 环境变量钩子，截图取证 |

## 每项功能的固定收尾动作

1. 逻辑进 `markdocs-core`（能单测的部分不许留在视图层）；
2. `examples/roundtrip` 对 `demo*.md` 与 `README.md` 跑一遍，确认没改动的行一个字节都不变；
3. 截图存成 `markdocs-<主题>.png`，README 对应小节补一段「为什么这么实现」；
4. `git commit` 一条，信息里写清「改了什么 / 怎么验的」。
