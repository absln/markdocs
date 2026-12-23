# MarkDocs 0.3 功能完善规划：对齐 Typora 手感层

> 基线：0.2.21（2026-12-23）。本文件是**当前有效**的下一阶段功能规划，不涉及文档校准、CI 或发布流程改造。
> 对照依据：Typora 官网特性页、`support.typora.io` 文档目录、`docs.typora.io/guide/shortcut-keys`；MarkDocs 侧逐项核对 `crates/core/src`、`crates/app/src` 与 `README.md`。
> 现行功能状态真源是 `FEATURE_SCOPE.md`；本规划每完成一项，须把该项状态回填到 `FEATURE_SCOPE.md` 并在 `CHANGELOG.md` 记版本。`ROADMAP.md`、`PLAN-0.2.md`、`IMPLEMENTATION_PLAN.md` 均已归档，不改动。

---

## 一、目标与边界

**一句话目标**：把 Typora 最核心的写作手感补齐，让 Typora 用户迁移过来在「复制粘贴 — 加粗标题 — 自动括号 — 专注写作」这条主链路上零摩擦；同时保住 MarkDocs 已经领先的中文排版、项目与成书能力。

**不是复刻 Typora**。MarkDocs 与 Typora 的能力是交叉关系，而非包含关系：

- 已对齐的核心链路：所见即所得与语法显形、表格/任务/脚注、自研公式与 Mermaid flowchart、代码着色与折叠、大纲/字数/明暗主题、多标签与快速打开、HTML/Word/PDF/EPUB/静态站导出、导入 docx/PDF/HTML。
- MarkDocs 明显更强：盘古之白 + 标点挤压 + IME 组合态参与排版、`.git` 项目根与文件树、`[[双链]]`/反链/改名保引用、项目级查找替换（写前备份 + 哈希校验）、整书 5 形态导出、百万字增量重排、草稿恢复/单实例/文件关联、自更新与多平台发行。
- 差距集中在**手感层**：剪贴板语义、格式快捷键与选区语义、自动配对、专注写作三件套、表格结构化操作、自动保存与历史版本。

**硬约束**（每项任务都必须遵守）：

1. 磁盘 `.md` 是唯一权威源；笔记目录除已有约定外不写缓存或私有格式，状态与备份只写 `%APPDATA%\MarkDocs\`。
2. 不引入外部运行时：不依赖 Pandoc、Node、LaTeX/MathJax 或系统浏览器内核做编辑期渲染；导出 PDF 继续走系统 Edge/Chrome 无头打印。
3. 工具链固定 Rust 1.100.1 + `gpui =0.3.0`；不新增重量级 crate。
4. 中文排版、IME 组合态、逐字节写回（未编辑块 `source` 原样吐回）是回归红线，任何新功能不得破坏。
5. 不破坏现有键位；与 Typora 冲突的键位按「第四节」处理。

---

## 二、逐项对照总表

| 模块 | Typora 能力 | MarkDocs 现状 | 判定 | 本规划动作 |
| --- | --- | --- | --- | --- |
| 所见即所得 | 块级即时渲染、行内标记智能显隐 | 停手 400ms 原地重排、光标处语法显形 | ✅ 已对齐 | 保持，补回归测试 |
| 行内样式 | 粗/斜/下划线/行内码/删除线/链接，`Ctrl+B/I/U/K/\`/Alt+Shift+5` | 只支持 `**` `*` `` ` `` `~~`；**只有 `Ctrl+B` 一个格式键** | ◐ 语法少、无快捷键 | P0-2 + P1-6 |
| 标题与段落 | `Ctrl+1..6`、`Ctrl+0`、`Ctrl+=/ -` 升降级 | 打字即渲染，无标题快捷键 | ❌ 缺 | P0-2 |
| 选区与块操作 | 选词 `Ctrl+D`、选行 `Ctrl+L`、选样式范围 `Ctrl+E`、选段 `Ctrl+Alt+P`、`Alt+↑↓` 移块 | 仅 `Shift+←/→` 与 `Ctrl+A` | ❌ 缺 | P0-2 |
| 复制粘贴 | 默认复制为 HTML、智能粘贴、复制为 MD、粘贴为纯文本 | 无 HTML 剪贴板读写 | ❌ 缺（**迁移第一痛点**） | P0-1 |
| 图片 | 粘贴即插、拖入、自动复制到资源目录、缩放、图床 | 拖入、`.assets/` 目录、PicGo 图床；无剪贴板粘贴、无缩放、alt 不保存 | ◐ | P0-1 + P1-10 |
| 表格 | `Ctrl+T` 插表、`Ctrl+Enter` 加行、拖列宽、移行列、删行 | TSV 模型可编辑、格内样式、列宽自适应；无结构化增删操作 | ◐ | P1-7 |
| 代码与图 | 100+ 语言、一键复制、行号；Mermaid 全套 | 17 种语言标签 + 4 种词法着色、折叠；自研 Mermaid flowchart | ◐ 广度不足、零依赖 | P2-13 / P2-14 |
| 公式 | MathJax 全套（AMS/mhchem/自动编号） | 自研 TeX 盒模型子集 | ◐ 有意收敛 | 不追平，见第五节 |
| 写作辅助 | 专注 `F8`、打字机 `F9`、禅 `Ctrl+Shift+Enter`、全屏、自动配对、Emoji、Snippets | **全部没有** | ❌ 整块缺失 | P0-3 / P0-4 / P2-17 |
| 目录与跳转 | `[TOC]`、标题锚点、自动标题编号 | 大纲侧栏（过滤/跟随滚动）、脚注跳转；无正文 `[TOC]` | ◐ | P1-5 / P2-18 |
| 查找替换 | 正则、全词匹配、当前/项目替换 | 当前+项目替换（带备份与哈希校验）；无正则/全词 | ◐ 弱在选项 | P1-8 |
| 文件与恢复 | 自动保存、版本历史、侧栏文件筛选、分屏 | 手动保存、草稿恢复、项目替换备份、文件树、多标签；无自动保存/分屏 | ◐ 缺安全感 | P1-6 / P2-15 |
| 主题与外观 | 自定义 CSS 主题、写作区宽度、行号 | 明暗主题 + JSONC 配色覆盖、字号、行距、侧栏可拖 | ◐ 非 CSS 体系 | P2-19（仅扩参数） |
| 快捷键 | 全部可自定义、命令面板 `Ctrl+Shift+P` | 40 条硬编码、无命令面板 | ❌ 缺 | P1-9 |

---

## 三、任务清单

估时以「人日」计，只作排期参考。每项列出落点、交互口径、验收与风险，可直接拆成实施单。

### 第一档 · P0：迁移阻力最大的 4 件（建议作为一个交付批次，先做完）

| ID | 任务 | 落点 | 交互与实现口径 | 验收 | 估时 |
| --- | --- | --- | --- | --- | --- |
| P0-1 | 剪贴板语义 + 图片粘贴 | 新 `app/src/clipboard.rs`；`app/src/main.rs`（`EntityInputHandler` 的 `copy`/`paste` 分派）；复用 `core/src/export/mod.rs::to_html` 与 `core/src/import.rs::from_html` | Windows `CF_HTML` / `CF_UNICODETEXT` 读写；菜单「编辑 → 复制为 HTML / 复制为 Markdown / 粘贴为纯文本 / 粘贴图片」；默认复制带 HTML（纯文本编辑器仍收到 Markdown），默认粘贴识别 HTML 转 Markdown（对齐 Typora 智能粘贴）；剪贴板含 PNG 时按 `Ctrl+V` 存进 `<文档名>.assets/` 并插入相对路径 `![](相对路径)` | 从网页复制标题+粗体+链接粘进 MarkDocs 保留结构；从 MarkDocs 复制粘进 Word 保留样式；`Shift+Ctrl+V` 粘纯文本；截图 `Ctrl+V` 后 `Ctrl+S` 再打开图片正常显示；不破坏 `Block.images` 偏移 | 1.5d |
| P0-2 | 全套格式快捷键 + 选区语义 | `app/src/menu.rs`（动作与菜单项）、`app/src/main.rs`（`bind_keys` + `menu::MenuAction` 分派）、`core/src/editor.rs`（选区/块移动操作） | `Ctrl+I` 斜体、`Ctrl+U` 下划线、`Ctrl+Shift+\`` 行内码、`Alt+Shift+5` 删除线、`Ctrl+K` 链接、`Ctrl+1..6` 标题、`Ctrl+0` 段落、`Ctrl+=/ -` 升降标题级；`Ctrl+D` 选词、`Ctrl+L` 选行、`Ctrl+E` 选样式范围、`Ctrl+Alt+P` 选段、`Alt+↑↓` 移动块/行、`Ctrl+\` 清除格式。下划线与清除格式若模型暂不支持，先在 `core` 补最小 `run` 标记，不允许静默丢字节 | 快捷键表逐条实测；选区后再 `Ctrl+B` 只作用于选区；`Alt+↑↓` 后 `Ctrl+Z` 一次退回；`markdown()` 往返逐字节一致 | 1.5d |
| P0-3 | 自动配对 | `core/src/editor.rs`（`replace_text_in_range` / `composition` 判定）、`app/src/main.rs`（键输入入口） | 配对 `()` `[]` `{}` `「」` `『』` `“”` `‘’` `""` `''` 与 `**` `*` `` ` `` `~~`；输入左符自动补右符并夹住光标，光标已在右符前则跳过，选中文本时包裹选区，退格删除空配对；**IME 组合中（`Editor.composition.is_some()`）一律不触发**，中文标点可由 `ui.txt` 开关 | 中文引号与括号配对在真实输入法下不误触；包裹选区、跳过闭合、退格删空对三项均有单测；配对产生的字节不污染 `source` 写回 | 1d |
| P0-4 | 专注 / 打字机 / 禅模式 | `app/src/render.rs`（绘制淡化与 chrome 显隐）、`app/src/main.rs`（滚动与状态）、`app/src/menu.rs`（视图组） | `F8` 专注（淡化非当前块，仅改绘制颜色不改排版）、`F9` 打字机（滚动时保持光标行居中）、`Ctrl+Shift+Enter` 禅模式（隐藏标题栏/侧栏/状态栏，再按还原）、`F11` 全屏；模式状态写 `ui.txt`；打字机滚动需与大纲高亮 `outline_active` 联动 | 四种模式切换后输入、光标、滚动、大纲高亮均正确；深浅主题下淡化色可读；禅模式有明确退出提示 | 1d |

**P0 交付判据**：从 Typora 打开同一篇中文长文，依次完成「网页复制粘贴 → `Ctrl+I/U/K/1` 排版 → 输入中文引号与括号 → `F8`/`F9` 写作 → 保存重开」，全程无内容损坏、无键位误触；`cargo test --workspace` 全绿。

**P0 落地情况（0.3.0，2026-12-24）**：P0-1 / P0-2 / P0-3 / P0-4 四项已完成，实际做法与上表有三处偏离，均因既有约束：

1. `Ctrl+U` 下划线**未做**：`model::Style` 没有下划线，`inline.rs` 也不解析行内 HTML，包 `<u>` 只会显示字面标签。要做得先给模型加行内标记，属于改数据模型，不在本批。
2. `Ctrl+0` / `Ctrl+=` / `Ctrl+-` 已被「字号复位 / 放大 / 缩小」占用，本批按「不破坏现有键位」处理：段落用 `Ctrl+Alt+0`，标题升降用 `Ctrl+Alt+=` / `Ctrl+Alt+-`。用户可在设置里自行改键。
3. 禅模式收掉了标签条、侧栏与状态栏，**标题栏保留**（菜单、主题、设置、窗口按钮都在上面，整条藏掉就没法退出）。
4. `Ctrl+Shift+P` 命令面板不在本批（见 P1-9）；自定义快捷键已在 0.2.22 落地。

---

### 第二档 · P1：长文与结构化写作（6 件，建议在 0.3.1 交付）

| ID | 任务 | 落点 | 交互与实现口径 | 验收 | 估时 |
| --- | --- | --- | --- | --- | --- |
| P1-5 | `[TOC]` 与标题锚点 | `core/src/model.rs` / `core/src/inline.rs`（识别）、`core/src/export/{mod,docx,print,site}.rs`（导出）、`app/src/render.rs`（显示层） | 独立一行的 `[TOC]` 生成可点击目录；标题自动带稳定锚点（复用 `index.rs` 的标题提取与 slug 规则）；目录**由显示层生成、不写回 `.md`**，保持权威源干净；导出 HTML/Word 同步带目录 | 插入 `[TOC]` 后增删标题即时更新；点击目录跳到对应块；保存后 `.md` 里仍只有 `[TOC]` 一行 | 1d |
| P1-6 | 自动保存 + 历史版本 | `app/src/main.rs`（定时器）、`app/src/persist.rs`、`app/src/drafts.rs` | 可配置间隔（默认 60s，仅对已命名且有改动的文档触发），**必须走 `save_to()` 的 mtime/hash 外部冲突校验**，冲突时不覆盖、只提示；每次自动保存前把上一版快照存 `%APPDATA%\MarkDocs\backup\auto\<时间戳>\`，保留最近 N 份（默认 20）；设置页提供「自动保存开关 / 间隔 / 查看历史版本」；自动保存成功后清掉对应草稿 | 自动保存后关窗不再提示未保存；外部改过文件时不覆盖；历史版本能一键对比/恢复；与 P1-9 项目替换的备份目录口径统一 | 1.5d |
| P1-7 | 表格结构化操作 | `core/src/editor.rs`（TSV 行列操作）、`app/src/main.rs`（`bind_keys`）、`app/src/render.rs`（列宽拖动命中） | `Ctrl+Alt+T` 插表（避开 `Ctrl+T` 冲突，见第四节）、`Ctrl+Enter` 下方加行、`Ctrl+Shift+Backspace` 删行、`Alt+←/→` 移列、`Tab` 末格自动补行、鼠标拖列分隔线调宽（宽度写进 `TableLayout` 覆盖表，不改 TSV 原文） | 每条操作可 `Ctrl+Z` 一步退回；未编辑过的表格仍逐字节写回；列宽拖动后光标命中不漂移 | 1.5d |
| P1-8 | 查找选项：正则 + 全词匹配 | `core/src/editor.rs::find_all`、`app/src/render.rs`（查找面板开关）、`app/src/main.rs` | 查找面板增加 `Aa`（区分大小写）、`W`（全词）、`.*`（正则）三个开关，状态存 `ui.txt`；正则走 `regex` crate（若已传递依赖则不加新依赖，否则评估最小实现）；项目替换同步支持这三个开关 | 中文全词边界按 Unicode 词边界处理不误切；非法正则给出可读提示不崩；替换后仍走备份 + 哈希校验 | 1d |
| P1-9 | 命令面板 + 自定义快捷键 | 新 `app/src/commands.rs`（动作清单与模糊匹配）、`app/src/persist.rs`（`keymap.txt`）、`app/src/menu.rs`、`app/src/main.rs`（`bind_keys` 合并） | `Ctrl+Shift+P` 列出全部动作，输入即筛、回车执行；`%APPDATA%\MarkDocs\keymap.txt` 用 `键位=动作ID` 行格式覆盖默认绑定，坏行忽略并在状态栏提示；菜单右侧显示当前键位，与绑定表同源生成，避免两处漂移 | 全部菜单动作都能从命令面板调到；改键后重启生效且菜单文案同步；无键位冲突检查通过 | 1.5d |

> 自定义快捷键已在 0.2.22 完成（`app/src/keymap.rs` 一张表 + `%APPDATA%\MarkDocs\keymap.txt` + 设置页录制态）；**剩下的是命令面板 `Ctrl+Shift+P`**。
| P1-10 | 图片能力补齐 | `core/src/model.rs` / `core/src/inline.rs`（alt 与尺寸）、`app/src/image.rs`、`app/src/render.rs` | 序列化保留 `![alt](path)` 的 alt；支持 `![](path){width=240}` 或 `<img src="..." width="240">` 拖拽缩放（拖动角标改尺寸，不碰文本主体）；网络图只读显示（失败显示占位框 + 重试，复用 `image.rs` 现有逻辑） | 编辑后 alt 不丢；缩放后保存重开尺寸一致；图片前后打字不破坏 `Block.images` 偏移 | 1d |

---

### 第三档 · P2：进阶与差异化（按需取舍，10 件）

| ID | 任务 | 落点 | 口径与验收 | 估时 |
| --- | --- | --- | --- | --- |
| P2-11 | 大纲折叠 / 级别过滤 | `app/src/outline.rs`、`app/src/render.rs` | 标题行支持折叠/展开子级，顶部 `H1/H2/H3` 级别开关；沿用 `outline_filter_follow_and_scroll` 的纯函数结构 | 0.5d |
| P2-12 | YAML Front Matter 可视化属性块 | `core/src/model.rs`（`FrontMatter` 块）、`app/src/render.rs` | 文件开头 `---` 包裹的 YAML 显示为键值属性区，可增删字段；未编辑时逐字节写回；索引与 `project.md` 元数据读取口径对齐 | 1d |
| P2-13 | 代码块一键复制 / 行号 | `app/src/render.rs`（头部条按钮） | 头部条加「复制」按钮写纯文本到剪贴板（复用 P0-1）；可配行号，行号是装饰不参与文本偏移 | 0.5d |
| P2-14 | Mermaid 扩展图种 | `core/src/mermaid.rs`、`app/src/render.rs` | 按 `sequenceDiagram` → `classDiagram` → `gantt` 顺序扩；不认的语法仍退回源码显示；`subgraph` 分组与配色随后评估 | 3d |
| P2-15 | 分屏 / 拖出窗口 | `app/src/main.rs`、`app/src/tab.rs`、`app/src/render.rs` | `Ctrl+Alt+\` 右分屏，同一文档可两处视图；标签拖出窗口建新窗口（复用单实例转发通道）。改动涉及窗口与标签生命周期，风险最高，需单独评估 | 3d |
| P2-16 | 写作区宽度调节 | `app/src/settings.rs`、`app/src/render.rs` | `ui.txt` 增加 `contentw=`（默认版心宽度，0=自适应），与字号/行距同路径重建排版缓存 | 0.3d |
| P2-17 | Smart Punctuation / 文本片段 / Emoji 补全 | `core/src/editor.rs`、`app/src/main.rs` | `--` → `—`、`...` → `…`、直引号转弯引号（中文写作默认可关）；`:emoji:` 或 `\` 触发补全；Snippets 用纯文本模板存 `%APPDATA%\MarkDocs\snippets.txt` | 1d |
| P2-18 | 标题自动编号 | `core/src/export/*`、`app/src/render.rs` | 导出时可配「1. / 1.1」多级编号（CSS counter + Word/EPUB 同步），仅影响显示与产物，不改 `.md` | 0.5d |
| P2-19 | 主题排版参数扩展 | `app/src/theme_file.rs`、`app/src/settings.rs` | 继续走 JSONC 字段覆盖，不加 CSS 引擎：增加行距范围、段间距、块引用样式、代码字体等参数 | 0.5d |
| P2-20 | 拼写检查 | `app/src/render.rs` | 英文拼写检查（Windows 系统拼写 API 或词典），中文不查；可开关。收益相对低，放到最后 | 1.5d |

---

## 四、键位冲突与取舍

Typora 与 MarkDocs 已有键位有 3 处重叠，实施前先定口径，**不破坏现有用户肌肉记忆**：

| 键位 | Typora | MarkDocs 现状 | 本规划处理 |
| --- | --- | --- | --- |
| `Ctrl+T` | 插入表格 | 明暗主题切换 | 插表用 `Ctrl+Alt+T`；P1-9 自定义键位上线后，用户可自行把 `Ctrl+T` 改回插表 |
| `Ctrl+Shift+I` | 插入图片 | 反链面板 | 插图片走菜单/拖拽/粘贴，不抢反链；或待自定义键位后由用户调整 |
| `Ctrl+Shift+M` | 公式块（Windows） | 重命名当前文件 | 公式块走菜单与 `$$` 输入，不抢重命名 |
| `Ctrl+Shift+E` | 用上次格式导出 | 导出 HTML | 语义接近，保持现状 |
| `Ctrl+P` / `Ctrl+/` | 快速打开 / 源码模式 | 快速打开 / 源码模式 | 已一致 |

P0 / P1 新键位（`Ctrl+I/U/K/1..6/0/=/ -/D/L/E/\`、`Ctrl+Shift+P`、`Alt+↑↓`、`F8/F9/F11`、`Ctrl+Shift+Enter`）在现有绑定表中均为空，可直接占用。

---

## 五、明确不做（Not in scope）

| 不做项 | 理由 |
| --- | --- |
| 引入 Pandoc 做导入导出 | 破坏「单文件 exe、零外部运行时」；现有 `export/*` 与 `import.rs` 已覆盖主要格式 |
| 接入 MathJax / KaTeX 完整引擎 | 自研 TeX 盒模型是零依赖与秒开的基础；公式子集有意收敛，认不出的命令按字面显示不吞字 |
| 社区 CSS 主题生态 / 自定义 CSS 渲染 | GPUI 自绘不走浏览器 CSS；主题继续用 JSONC 字段覆盖（P2-19） |
| 任意 HTML 标签内嵌渲染 / 视频嵌入 | 会引入 HTML 布局引擎，且与「纯 `.md` 权威源」和性能预算冲突 |
| iPic（macOS 专属图床） | 已有跨平台的 PicGo 图床 |
| 实时多人协作 / 云同步 | 定位是本地工具，数据主权归用户；跨设备靠网盘或 git |
| 完整 LaTeX 环境（`\begin{aligned}`、重音等） | 同 MathJax 一行；如确有需求再评估独立渲染后端 |
| Mermaid 全图种一次性追平 | 按使用频率渐进扩，且必须保持「解析不了就退回源码、绝不吞内容」的底线 |

---

## 六、版本切分与执行顺序

| 版本 | 内容 | 交付判据 |
| --- | --- | --- |
| **0.3.0** | P0-1 ~ P0-4 整批 | 从 Typora 迁移的核心写作链路无摩擦；`cargo test --workspace` 全绿；截图与单测覆盖四项 |
| **0.3.1** | P1-5 ~ P1-10 | 长文写作闭环：`[TOC]`、自动保存与历史版本、表格操作、查找选项、命令面板与自定义键位、图片补齐 |
| **0.4.0（视反馈）** | P2 中挑选 | 由真人试用反馈决定优先级，不一次性全做；P2-15 分屏单独评估 |

**推荐开工顺序**：P0-1 → P0-2 → P0-3 → P0-4 作为一个连续批次落地，改动集中在 `crates/app/src/main.rs`、`render.rs`、`menu.rs` 与新增 `clipboard.rs`，`crates/core` 只需少量补充；完成后统一更新 `README.md` 快捷键表、`FEATURE_SCOPE.md` 与 `CHANGELOG.md`。

**每项任务的完成检查**（缺一不可）：

1. `cargo test --workspace` 全绿；新增核心逻辑在 `crates/core` 写单测，交互在 `crates/app/src/tests_ui.rs` 补 headless 探针或 `MARKDOCS_*` 调试钩子截图。
2. `examples/roundtrip` 逐字节写回通过，特别是涉及文本插入/删除/序列化的任务（P0-1、P0-2、P0-3、P1-7、P1-10、P2-12）。
3. 中文排版、IME 组合态、大文档首屏性能无回归（对照 `README.md` 基准）。
4. 快捷键变更同步 `menu.rs`、`bind_keys`、`README.md` 三处；P1-9 之后改为单一来源。
5. 功能状态回填 `FEATURE_SCOPE.md`，`CHANGELOG.md` 记版本与已知边界。

---

## 七、风险与开放问题

| 风险 / 问题 | 说明 | 处理口径 |
| --- | --- | --- |
| `CF_HTML` 与 `CF_UNICODETEXT` 的选区范围 | GPUI 自带剪贴板路径与本仓自绘选区可能不一致；HTML 片段的 `StartHTML`/`EndHTML` 偏移需按 UTF-8/UTF-16 分别换算 | P0-1 先做最小可用（复制全文/选区 HTML，粘贴纯文本与 HTML），用真实 Word/网页互粘验证后再扩展 |
| 自动保存 vs 草稿恢复 vs 外部改动 | 三者都会写盘，容易互相覆盖 | 统一收口到 `save_to()`：写前校验 mtime/hash，冲突只提示不覆盖；自动保存成功后删除对应草稿 |
| 自动配对破坏 IME 或源码模式 | 组合态插配对符会打乱拼音；源码模式下不应自动配对 | 仅在渲染模式且 `composition.is_none()` 时启用；源码模式默认关闭（可配） |
| `[TOC]` 生成的目录与导出一致性 | 显示层生成与导出层生成若规则不同会出现「看到的和导出的不一样」 | 共用 `core` 的标题提取与锚点 slug 函数 |
| 自定义键位与菜单 accel 双源 | Windows 菜单快捷键与 `cx.bind_keys` 分开配置，易漂移 | P1-9 让菜单文案从绑定表生成，并加一条 parity 测试 |
| 新增 40+ 快捷键的可发现性 | 一次加太多键用户记不住 | 随 P0 更新「帮助 → 快捷键」页与 `README.md`；P1-9 补命令面板 |
| `Alt+↑↓` 移块与 `Alt+Left/Right` 导航 | Windows 系统菜单加速键可能拦截 `Alt` 组合 | 实施时先在真机验证 `Alt` 组合可达性；若被系统吞掉，改用 `Ctrl+Shift+↑↓` |
