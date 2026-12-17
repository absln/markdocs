# MarkDocs 路线图

目标：把 MarkDocs 从「验证可行性的原型」推到「能每天用的 Typora 替代品」。
判断标准不是功能数量，而是：**打开一篇真实的长文档、写两小时、不别扭**。

## 现状（已完成）

| 能力 | 实现位置 | 验收 |
| --- | --- | --- |
| 文档模型 / Markdown 原地读写 | `core/model.rs`、`core/inline.rs` | 52 项单测 + `roundtrip` 逐行 diff |
| 段落级排版缓存 + Fenwick 前缀高度 | `core/layout.rs` | 100 万字基准：输入 P50 0.0026 ms |
| 三套偏移量（UTF-8/UTF-16/字素簇） | `core/offsets.rs` | 单测覆盖组合符、emoji、旗帜 |
| 光标处语法显形、代码块着色、块级/行内图片、行内链接 | `app/main.rs` | 截图 + `demo*.md` |
| 标题粗体、折行不缩进、图片按 DPI 折算、上下键按列穿行 | `core/layout.rs`、`app/main.rs` | 单测 + 截图 |
| 文件：打开 / 保存 / 另存为 / 关窗确认 | `app/main.rs` | 截图 + `WM_CLOSE` 验证 |

## 优先级队列

按「用户每天都会用到」→「偶尔用到」排序。每项都写清落点，避免又变成纸上分析。

### P0 · 下一个里程碑（约 8–10 人日）

1. **查找替换 `Ctrl+F`（3 天）**
   - 落点：`app/main.rs` 新增 `search_open / query / hits / cur`，`DocElement` 的 prepaint 多一层「命中高亮」quad（黄色 `#ffe58f80`，当前命中橙色）。
   - 关键决策：这是第一个**非正文输入框**。两条路——(a) 复用 `EntityInputHandler` 开第二个 focus handle（IME 正确、代码多）；(b) 只吃 `KeyDownEvent.key_char`（快，但中文输入法候选框位置不对）。先做 (b) 打通交互，再按需升级到 (a)。
   - 验收：截图显示命中数 `3/12`、当前命中高亮、`Esc` 关闭后高亮消失；`find_all` 逻辑进 core 并单测（大小写敏感、跨块、重叠）。

2. **列表与引用的编辑语义（2 天）**
   - 回车自动延续 `- ` / `1. ` / `> `；空条目回车退出列表（Typora 行为）；`Tab` 缩进一层、`Shift+Tab` 退一层。
   - 落点：`core/editor.rs::enter` 里已经有 `split_prefix` 的能力，扩成「返回下一块前缀」；纯文本层面的前缀增删，不引入新模型。

3. **撤销粒度收敛（1 天）**
   - 现在每次 `insert_text` 都压一次 undo，连打一行字要按 20 次撤销。改成「按时间窗 + 相邻位置合并」：同类输入 500 ms 内合并成一步，回车/切块/跨块立即断开。
   - 落点：`core/editor.rs` 的 `Undo::Text` 增加 `kind` 与时间戳。

4. **智能 Home / End（0.5 天）**
   - 第一次按 Home 到行首可视位置（折行处），再按一次到段落首；End 反之。落点：`ParaLayout::locate` 已有行信息，`Editor` 记住「上次是否已在行首」。

5. **中文 IME 收尾（1 天）**
   - 组合态下候选窗跟随光标（现在只有光标本身跟随）、组合态文字不参与语法显形、`Esc` 取消组合。

### P1 · 结构类语法（约 12–15 人日）

6. **表格（6 天，最大一块）**
   - 解析：`inline.rs` 增加 `BlockKind::Table`，行 × 列的纯文本网格，保留原始 `source` 以便未改动时原样写回。
   - 排版：`layout.rs` 里表格是**唯一需要二维布局**的块——每列宽度取该列最宽单元格（测量两遍：先量后定宽），再逐行排。这块要单开一个 `table.rs`，别塞进 `layout_block`。
   - 交互：单元格内光标、Tab 跳下一格、行末 Tab 追加一行。
   - 验收：`roundtrip` 不改表格一个字都不许变；渲染截图对齐。

7. **任务列表 `- [ ]` / `- [x]`（2 天）**：`BlockKind::Task(bool)`，点击方框切换（落到 undo 栈）。

8. **引用式链接与自动链接（2 天）**：`[a]: url` 定义表挂在 `Document` 上，`[文字][a]` 与裸 URL 识别。

9. **脚注（2 天）**：`[^1]` 上标 + 文末定义区，跳转用 `open_link` 同一套滚动定位。

10. **分隔线 / 缩进代码块（1 天）**：`---` 已支持；四空格缩进块转 `CodeFence(None)`。

### P2 · 视图与工程（约 10 人日）

11. **大纲侧栏（3 天）**：左侧 240px 抽屉，列出所有标题，点击滚动到块；`app` 层加一个 `outline_open`，不碰 core。
12. **主题与字号（2 天）**：抽 `Theme` 结构体（正文/标题/代码/链接/选区/背景），明暗两套；`Ctrl+滚轮` 改 `FONT_SIZE` 并重建 metrics（要重测字宽，代价可接受）。
13. **最近打开 + 拖拽打开（2 天）**：`%APPDATA%\MarkDocs\recent.json`；`on_drop` 收 `ExternalPaths`。
14. **多标签（3 天）**：`Document` 实例化多个 `MarkDocs`，需要一个 `TabBar`；关窗确认逻辑要提升到「有任一脏标签」。
15. **导出 HTML / PDF（2 天）**：HTML 直接由 `serialize_document` 走一遍简单模板；PDF 建议走系统打印（`PrintWindow` 不行，需要 WebView 或 `pdfium`，先做 HTML）。

### P3 · 高级排版（按需）

16. **代码块语言选择与折叠（2 天）**：语言下拉 + 超过 30 行折叠，`highlight.rs` 已经是「换一个函数就能换 lexer」的结构。
17. **数学公式（4 天）**：`$...$` 与 `$$...$$`，渲染走 `latex` → SVG → `RenderImage`，公式块按图片对象参与排版（复用行内对象那套 `Piece::Image`）。
18. **Mermaid 图（3–5 天）**：同上，外部进程渲染成图片再贴。
19. **增量解析（3 天）**：现在打开文档是「全量 parse + 全量首排」。长文档二次打开可以按块缓存 parse 结果（key = 源行哈希），首屏只排可见块。

## 工程债 / 风险清单

| 项 | 影响 | 处理 |
| --- | --- | --- |
| `vendor/gpui` 是本地补丁 | 上游发版后要重新对 | 升级时先删 `[patch.crates-io]` 试编译，报错处再补 |
| `overflow_hidden` 对自绘 `Element` 不生效 | 正文超出可视区靠状态栏遮挡 | 已在 `paint` 前用 `bounds` 手动跳过不可见块，别再依赖父级裁剪 |
| `shape_line` 不能含 `\n` | 一行一段的切分逻辑必须严谨 | 保留现有 debug_assert 兜底 |
| 图片同步解码 | 大图会卡首帧 | P1 之后挪到后台线程，接口不变（`image_for` 返回 `Option`，改成 pending 状态 + `cx.notify`） |
| 物理按键自动化不可靠 | `Ctrl+S` 只能靠 roundtrip 间接验证 | 关键路径都留 `MARKDOCS_*` 环境变量钩子，截图取证 |

## 每项功能的固定收尾动作

1. 逻辑进 `markdocs-core`（能单测的部分不许留在视图层）；
2. `examples/roundtrip` 对 `demo*.md` 与 `README.md` 跑一遍，确认没改动的行一个字节都不变；
3. 截图存成 `markdocs-<主题>.png`，README 对应小节补一段「为什么这么实现」；
4. `git commit` 一条，信息里写清「改了什么 / 怎么验的」。