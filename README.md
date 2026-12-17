# MarkDocs

用 **Rust + GPUI** 写的 Typora 类 Markdown 编辑器原型。目标不是"能跑"，而是验证三件最难的事能不能扛住：

1. 文档模型与渲染分离（Markdown 只是序列化格式）
2. 段落级排版缓存（改一个字只重排一个段落）
3. UTF-8 / UTF-16 / 字素簇 三套偏移量互转（中文输入法的基础）

## 结构

```
crates/core/          零依赖核心库（可单测、可基准）
  model.rs            Block / Run / Style / BlockKind / Document
  inline.rs           inline 语法解析、序列化、幽灵标记
  highlight.rs        代码块词法着色（关键字/字符串/注释/数字/类型）
  layout.rs           断行 + 段落高度缓存（Fenwick 前缀树）
  offsets.rs          UTF-8 ↔ UTF-16 ↔ 字素簇
  editor.rs           光标、选区、输入、撤销、IME 组合
crates/app/           GPUI 视图层（Element + EntityInputHandler）
vendor/               gpui 0.3.0 / gpui-macros 0.3.0 的本地补丁
demo.md               功能演示：块级图片与加粗对照
demo-inline.md        功能演示：段落内与文字同 baseline 的行内图片
demo-links.md        功能演示：行内链接、幽灵方括号、Ctrl+点击
demo-heading.md      功能演示：标题折行不缩进 vs 正文续行缩进
demo-footnotes.md    功能演示：脚注上标 + 文末定义区
demo-code-indent.md  功能演示：四空格缩进代码块
demo-icon.png         72×24 的小图标，专为演示"和文字同一行"准备
shot.ps1              抓窗口截图的小脚本（PrintWindow + 高 DPI 感知）
```

源码仓库：`D:\dev\MarkDocs`。

## 快捷键

| 键 | 动作 |
| --- | --- |
| `Ctrl+S` | 保存（未命名文档会转成「另存为」） |
| `Ctrl+Shift+S` | 另存为，写成功后当前文档指向新文件 |
| `Ctrl+O` | 打开另一个 .md（有未保存改动时先拦下来） |
| `Ctrl+Z` / `Ctrl+Shift+Z` | 撤销 / 重做 |
| `Ctrl+B` | 加粗 |
| `Ctrl+A` | 全选 |
| `Tab` / `Shift+Tab` | 插入 / 退掉 4 个空格缩进（在表格里 `Tab` 是跳到下一格） |
| `Ctrl+Shift+O` | 开关左侧大纲（点标题跳到那一节） |
| `Home` / `End` | 智能行首 / 行尾：先到当前折行的两端，再按一次到段落两端 |
| `Ctrl+点击链接` | 用系统浏览器打开 |
| `Ctrl+点击脚注上标` | 跳到文末对应的脚注定义 |
| `Ctrl+T` | 明暗主题切换 |

## 运行

```powershell
cargo run -p markdocs-app                     # 内置示例文档
cargo run -p markdocs-app -- .\README.md      # 打开任意 md
cargo run -p markdocs-app -- .\demo.md        # 图片与加粗的演示
cargo run -p markdocs-app -- .\demo-inline.md # 段落内的行内图片对象
cargo run -p markdocs-app -- .\demo-links.md  # 行内链接、幽灵方括号、Ctrl+点击
cargo run -p markdocs-app -- .\demo-heading.md # 标题折行不缩进 vs 正文续行缩进
cargo run -p markdocs-app -- .\demo-tasks.md  # 任务列表：勾选框、已完成灰字、点击切换
cargo run -p markdocs-app -- .\demo-table.md  # 表格：表头、网格线、三列对齐
cargo run -p markdocs-app -- .\demo-links-ref.md  # 引用式链接、裸地址、隐藏的定义行
cargo run -p markdocs-app -- .\demo-footnotes.md  # 脚注：上标、文末定义区、Ctrl+点击跳转
cargo run -p markdocs-app -- .\demo-code-indent.md # 四空格缩进代码块
$env:MARKDOCS_OUTLINE=1; cargo run -p markdocs-app -- .\README.md  # 左侧大纲侧栏
cargo test -p markdocs-core
cargo run --release --example bench -p markdocs-core

# 三个验证用的小工具
cargo run -p markdocs-core --example roundtrip -- README.md   # 改一块再写回，看哪些行变了
cargo run -p markdocs-core --example lines -- "一段文字" 604    # 看这段在给定宽度下怎么断行
cargo run -p markdocs-core --example pieces -- demo-inline.md 2 # 看某块每行的片段（文本/图片）和 x 偏移
```

调试光标位置（用来给"图片后面的光标"这类抢不到前台的场景截图取证）：

```powershell
$env:MARKDOCS_CARET="2:25"; .\target\debug\markdocs-app.exe .\demo-inline.md
```

另一个调试入口 `MARKDOCS_DIRTY=1` 让文档一启动就带脏标记，用来验证关窗确认层（正常路径要真敲键盘才会变脏）。

`MARKDOCS_FIND="加粗"` 让查找面板一启动就是打开状态并停在第 1 个命中，用来截图取证（合成按键抢不到前台，触发不了 `Ctrl+F`）。

`MARKDOCS_TOGGLE="2,4"` 启动即翻转这几块任务项的勾选状态，用来给勾选框渲染截图；它顺手把 `saved_rev` 对齐，所以截图里不会出现脏标记。

截图（`shot.ps1` 用 `SetProcessDPIAware` + `PrintWindow` 抓窗口，绕开高 DPI 下 `GetWindowRect` 返回虚拟化尺寸的问题）：

```powershell
& pwsh -NoProfile -File .\shot.ps1            # 只截图，输出 shot-saved.png
& pwsh -NoProfile -File .\shot.ps1 -Typing    # 额外注入 "abc" 和 Ctrl+S，验证脏标记
& pwsh -NoProfile -File .\shot.ps1 -Close     # 发 WM_CLOSE，验证未保存时的确认层
```

## 基准（release，100 万字符 / 46792 块）

| 操作 | 耗时 |
| --- | --- |
| 打开（解析 + 首屏排版） | 14.04 ms |
| 输入 1 字符（含视口重建） | P50 0.0026 ms / P95 0.0039 ms |
| 退格 | P50 0.0025 ms |
| 回车切分块 | 0.4561 ms |
| 滚动 | P50 0.0006 ms |

对照全量重排 7.05 ms，单字符编辑提速约 **2700×**，累计只做了 867 次段落排版。

## 为什么能这么快

- 每次输入只脏化一个块，`LayoutCache` 只重排它，高度差通过 Fenwick 前缀树 `O(log n)` 更新，`y_of` 也是 `O(log n)`。
- 视口查询只返回可见块，不遍历文档。
- 排版用的字符宽度来自 GPUI 真实字形度量：把所有出现的字符排序去重拼成一串、只 shape 一次，用 `x_for_index` 的差值反推每个字符的推进宽度，喂回核心 `Metrics.measure`，所以核心算出来的断行和屏幕上的完全一致。

## 已经做到

- **明暗主题**：整套配色收进 `Theme`（26 个字段：正文、幽灵标记、代码、词法 token、表格、大纲、状态栏、遮罩……），`LIGHT` / `DARK` 两张常量表，渲染时统一走 `th()` 取色，`Ctrl+T` 翻转一个 `AtomicBool` 就换肤——不碰文档、不碰排版，下一次绘制全部跟着变。
  一个坑：正文颜色原来取自 `window.text_style().color`（窗口默认色，恒为深灰），深色主题下标题仍是黑的，改成显式取 `th().text`。`MARKDOCS_DARK=1` 可以深色启动（截图用）。

- 光标处语法显形：光标落在某块时，`# `、`**`、`` ` ``、`~~` 这些标记以灰字插回原位置，光标移走就消失。
  实现方式是给每块生成一份"显示串 + 源字节↔显示字节映射"，排版、光标、选区都在显示坐标系里算，再映射回源字节。
- 代码块有灰底 + Consolas 等宽字体，行内代码有浅底和细下划线。
- 列表符号 `•`、有序编号 `1.`、引用竖线 `▌` 作为左侧装饰绘制，不参与文本偏移。
- `Ctrl+S` 写回原文件：没编辑过的块按 `Block.source` 原样写回，只重写真正改动的那块；状态栏显示保存路径。
- 未保存标记：`Editor.revision` 每次改动 +1，视图层拿它和"上次保存时的值"比对，不需要每敲一个字就序列化全文再比字符串。脏的时候标题栏出现 `●`、右下角变成橙色的 `● 未保存 · Ctrl+S 保存`。
- 代码块词法着色：`highlight.rs` 做一遍轻量扫描（关键字 / 字符串 / 注释 / 数字 / 类型），覆盖 Rust、JS、Python、Shell，按 token 切成多段 `TextRun` 交给 GPUI。不是精确语法分析，接 tree-sitter 只需替换这一个函数。
- 折行续行悬挂缩进：`Metrics.continuation_indent` 是排版参数而不是绘制偏移——续行缩进会吃掉可用宽度、影响断行位置，所以必须在 `layout_block` 里算，视图层只是把这一行的绘制起点右移同样的量。代码块不缩进。
- **块级图片**：`![alt](path)` 独占一行时解析成 `BlockKind::Image`，`text` 存 URL、原始行留在 `source` 里。核心只认"原始像素尺寸"这一个数字（由宿主读文件头填进 `Block.image`），据此算保持比例的显示尺寸：宽度取 `min(版心, 原宽)`，高度如实计入块高。核心不认识图片格式，换任何解码器都不用改排版代码。
- **图片是一个字符**：段落中间出现的 `![alt](url)` 不单独成块，而是把 `U+FFFC`（对象替换字符）写进 `text`，URL 和尺寸挂在旁表 `Block.images` 里。偏移量（UTF-8/UTF-16/字素簇）、光标、选区、撤销因此全部沿用原有逻辑——图片在文本里始终"占一个字符"，不需要第二套坐标系统。序列化时把 `U+FFFC` 还原成 `![alt](url)`（alt 暂未存模型，还原成空 alt）。
- **行内对象与文字同 baseline 混排**：一行由若干 `Piece` 组成——`Piece::Text { start, end, x }` 和 `Piece::Image { pos, x, w, h }`，每段自带自己的 x 偏移。排版时图片的显示宽高算好后参与行宽累计：小图（放得下、且高度不超过 1.6 倍行高）跟文字挤在同一行、按行底对齐；放不下或太高的图退回"独占一行"，和浏览器遇到大图的行为一致。绘制时逐段 `shape_line` 再各自 `paint` 到自己的 x 上——`shape_line` 不能把 `U+FFFC` 当字形排（GPUI 遇到未知码点会画豆腐块），所以一行必须切成多段来 shape。光标、选区、命中测试都按片段找位置：落在文本段里就 `x_for_index`，落在图片上就取图片左右沿。
  排版上的代价是 `Line` 不再等高：多了 `h` 和 `pieces` 两个字段，块高改成逐行累加，命中测试也从"除法找行"改成"累计高度找行"。这是 inline object 真正的成本所在，比"把图画上去"难的那部分。
- **图片位置跟着编辑走**：图片在模型里只是一个 `U+FFFC`，位置不会自己漂移，所以每次编辑都要维护 `Block.images` 的偏移——插入文本后续图片右移、删除区间内的图片随之丢弃、回车切块时后半段图片整体迁到新块、退格并块时图片按前块长度平移。不维护的后果是"在图片前面打一个字，保存后文件里图片变成一个裸控制字符"（这条有单测兜着：`typing_before_inline_image_keeps_it_serializable`）。
- **真加粗**：`msyh.ttc` 里只有常规字面，所以启动时额外把 `msyhbd.ttc` 也注册进文本系统，`FontWeight::BOLD` 才能拿到真粗体。`demo.md` 里留了粗体与常规的对照段。
- **行内链接**：`[文字](地址)`、`[文字](地址 "title")`、引用式 `[文字][标签]`、裸地址 `https://…` 统一解析成旁表 `Block.links: Vec<InlineLink { start, end, href, kind }>`。链接和图片不一样——链接里的文字就是普通文本，只是多一张区间表，偏移量、字素簇、撤销全都不用第二套坐标。
  `kind` 记的是**书写形式**（`Inline` / `Reference(标签)` / `Bare`）：序列化时按原样吐回去，不会因为你改了同一段里的一个字就把 `[t][a]` 改写成 `[t](url)`；裸地址本来就在文本里，序列化时一个标记都不加。
  引用式的标签存在 `collect_defs` 的文档级表里（标签小写、大小写不敏感），解析前先扫一遍全篇——所以定义可以写在文末、可以被多处引用；查不到的标签原样留成文字，不会变成死链。
  定义行 `[a]: url` 是**可见之外**的东西：它是一个 `BlockKind::LinkDef` 块，排版高度 0、不绘制，但原文留在 `source` 里所以能一字节不差写回；写回时它两侧也不补空行（否则每存一次就多几个空行）。光标上下穿行会跳过它。
  绘制时按链接边界把 `TextRun` 再切一遍（这一步曾经悄悄失效：普通样式段一口气吞掉整段文字，段里的链接永远轮不到染色，界面表现为链接全是黑字——现在有回归测试 `link_inside_plain_segment_gets_its_own_run` 盯着），链接文字染成 `0x1a73e8` 并加下划线；整个 `[文字](地址)` 在源文件里长度没变，但显示串里只剩文字，靠的还是那套"显示串 ↔ 源字节"双向映射。
  光标落在链接里时，两侧方括号以灰字现形标出范围，`Ctrl+点击` 用系统浏览器打开（只放行 `http/https/mailto`，其余一律拒绝并写进状态栏）。目标地址不进正文、只显示在右下角状态栏——地址是模型字段而不是文本，现出来也改不了，而当成 ghost 插进正文会顶穿版心（40 字符的 URL 足以把一行撑爆）。
  链接位置同样要跟着编辑维护：插在链接前整体平移、插在内部撑长区间、整段删掉就丢弃、被编辑切到就收缩，回车切块时把链接切成两段。单测覆盖 `typing_inside_link_grows_it` / `typing_before_link_shifts_it` / `deleting_link_text_drops_the_span` / `enter_splits_link_into_two` / `broken_link_syntax_falls_back_to_plain_text` / `link_ghost_markers_show_brackets`。
- 状态栏是正文下方独立的一行（不是浮层）：正文区 `flex_1` 占满剩余高度，状态栏通栏不透明，读长链接提示时不会和正文糊在一起。
- **文件管理**：`Ctrl+O` / `Ctrl+Shift+S` 走 GPUI 内置的 `cx.prompt_for_paths` 与 `cx.prompt_for_new_path`（Windows 侧就是 `IFileOpenDialog` / `IFileSaveDialog`，不用自己写 COM）。对话框是异步的：`cx.spawn_in(window, …)` 等 `oneshot` 回来，再 `update_in` 回到视图线程改状态，等待期间界面照常绘制。打开新文件会重新测字宽、重建文档并清掉图片缓存；另存为成功后当前文档改指新路径，`base_dir` 跟着换，相对路径图片才不会指向旧目录。
- **关窗未保存确认**：`window.on_window_should_close` 返回 `false` 就能拦住关闭，然后由视图层自己画确认层（`pending_close`）——不用系统 `MessageBox`，因为弹层在自绘坐标系里，截图和自动化都验得到，也不会让平台线程阻塞在我们的回调里。三个出口：保存并关闭（写盘成功才关）、不保存、取消。
- **标题**：整块按粗体排（`build_runs` 的 `heading` 参数），字号按级别缩放；标题折行不做悬挂缩进——缩进只对正文段落生效，标题续行和首行左对齐，和 Typora 的观感一致。
- **图片按屏幕缩放因子折算尺寸**：窗口 scale=2.0 时，一张 420px 宽的图按 210 逻辑像素摆放，正好一像素对应一个设备像素，不再被放大到 840 设备像素糊成一片。折算发生在 `image_size()`，核心库仍然只认"逻辑像素"这一个数字，换 100% 屏或改缩放比例都不用动排版代码。
- **上下方向键按列穿行**：`Editor.goal_x` 记住首次按上下键时的行内 x，之后逐行用 `ParaLayout::byte_at_x` 找回同一列，跨块时也按列还原到上一块的最后一行；横向移动、输入、撤销这些操作会清掉 `goal_x`，所以只有连续上下才会"沿一条竖线走"。
- 断行规则：中文可以在任意字间断，只有切在拉丁单词中间时才回退到上一个空格。空块只占一个空行，读进来再写出去不会把空行翻倍。
- **查找**：`Ctrl+F` 打开后，所有文本输入都改喂查询串（`EntityInputHandler::replace_text_in_range` 里先判 `search_open`），不碰文档，所以搜索框不需要第二个焦点，也不会把输入法状态搅乱。命中区间由核心 `Editor::find_all` 给出（大小写不敏感，按块跳过图片与分隔线），绘制复用选区的 quad 循环：淡黄是全部命中，橙色是当前命中，状态栏报 `命中 3/12`，`Enter` 跳下一个、`Esc` 关闭。
  多字节文本要小心：定位时若只按字节往后挪，第二次命中会切在汉字中间直接 panic（`find_all_handles_multibyte_repeats` 就是为此加的回归测试）。
- **列表语义**：回车在列表里延续当前级别（`Ordered(n)` 自动变 `n+1`），空条目再回车降级成普通段落（退出列表）；标题回车后新块是段落；代码块里回车只插一个换行、不再把围栏拆成两半。
- **缩进与智能 Home/End**：`Tab` 在光标处插 4 个空格、`Shift+Tab` 吃掉块首最多 4 个空格，两者都走文本编辑路径（撤销、序列化天然一致）；`Home`/`End` 先到当前折行的两端，再按一次才到段首/段尾。
- **撤销按"一次连续输入"合并**：`last_edit` 记住上一次落点与时间，同块、位置相接、间隔小于 600ms 的连续输入共用一份 `before` 快照，所以连打一个词、连按一串退格都只算一步；插入按落点、退格按起点对齐（退格后光标停在起点，用终点会对不上）。
- **大纲侧栏**：`Ctrl+Shift+O` 打开左侧 220px 抽屉，列出所有标题（级别越深字号越小、缩进越大），点一行就把光标放到那块、并把块顶滚到视口顶。
  只在视图层实现，core 一行没改：侧栏开着时正文可用宽度减 220、`plan_content_left` 重新居中，排版缓存按新宽度自动失效（`set_max_width` 本来就会清缓存）。
  点击命中不存状态：行高固定 26px、顶部留白 28px，用「相对窗口 y 落在第几行」直接算（`outline_row_index`，有单测钉边界），和绘制用同一组常量，两边不会漂。
- **表格（可编辑）**：`| a | b |` 后面紧跟 `| --- | :--: |` 才认定为表格（`looks_like_table` 要看下一行，所以解析循环从 `for` 改成了 `peekable`）。整张表是**一个块**，但它的 `text` 里存的是 **TSV**（`\t` 分格、`\n` 分行），网格只是这份文本的一种「视图」。
  这个选择是整件事的关键：光标、选区、撤销、UTF-16 偏移、行内样式全部复用正文那一套，**不需要第二套坐标系统**。反过来把网格当权威数据，就得再造一套「单元格 → 字节」的映射、一套选区模型、一套撤销记录。
  编辑语义因此全是自然结果：打字就是改文本；`Tab` 在表里是插 `\t`（跳到下一格）；`Enter` 是插 `\n`（新增一行）且不拆块；块首退格不合并——把 TSV 并进上一段会当场把表拆散。
  光标落到二维位置靠一条一次性反查：`TableLayout::cell_at` 把 TSV 字节扫成 `(行, 列, 格内偏移)`，`caret_x` 只量格内前缀宽度；点击反向走 `byte_at(row, x)`——先按 y 定行、再按 x 定列、格内逐字累加宽度。命中时所有文本按左对齐算（对齐只影响绘制），否则点在居中/右对齐的格里光标会左右跳。
  排版仍是先量后定：`layout_table` 先按列量最宽单元格（`Metrics.char_width` 累加），再定列宽、列左沿，高度 = 行数 × 行高；超出版心按比例压缩（每列保底 64px），放不下的在 `TableLayout.display` 里截断补 `…`——**模型不动**，只影响绘制。
  未编辑的表**一字节不差**写回（`source` 还在就原样吐）；改过之后 `serialize_block` 按 TSV + 对齐表重建 `| a | b |`。不做单元格内折行：折行会让行高变成一列一值，复杂度翻倍。
- **任务列表 `- [ ]` / `- [x]`**：解析成 `BlockKind::Task(bool)`，`text` 里只有正文、没有勾选框——所以偏移量、行内样式、光标、选区全都不用动，这是选 `bool` 而不是往文本里塞 `☐` 的理由。
  勾选框是绘图层画的 13px 圆角方框（未勾选白底灰边、勾选蓝底白勾），它不参与排版，但需要能被点中：每帧 prepaint 把方框的**窗口坐标矩形**记进 `task_boxes`，鼠标按下时先按坐标比一遍（`task_box_at`），命中就翻转状态并 `return`——点方框不挪光标，这是和点正文最重要的区别。
  翻转只改 `kind` 的一位，撤销走现成的 `Undo::Structure`（它本来就是「整块替换」语义，正好装得下类型变化），所以 `Ctrl+Z` 能退回去。已完成的行整行灰掉（`0x9aa0a6`），靠颜色和方框一起表达「做完了」。
- **脚注 `[^1]`**：正文里 `[^1]` 直接换成 Unicode 上标字符（`¹`、`¹²`）写进 `text`，标签记在旁表 `Block.footnotes: Vec<(起, 止, 标签)>` 里。用上标码点而不是「小字号 + 抬 baseline」，是因为前者不用改变行高、不用第二套排版参数，光标和折行照旧。
  序列化时按区间把上标还原成 `[^1]`，所以没编辑过的段落仍然写回原文；改过正文的脚注定义用块里记着的标签重新长成 `[^标签]: 正文`。
  定义行 `[^1]: 说明` 是 `BlockKind::FootnoteDef` 块：正文存在 `text` 里（可编辑），`source` 存原始行（写回时原样吐）。它在界面上**是可见的**——和链接定义行不同，文末不留一块灰色空白更符合阅读习惯；每行开头由一个常驻 ghost 标出灰色上标标签（`¹  `），看起来就是 Typora 文末的脚注区。
  上标和链接共用同一套染色与命中：`Ctrl+点击` 上标 → 光标跳到对应定义块并把块顶滚到视口顶（不开浏览器，走 `jump_to_footnote`）。
- **缩进代码块**：四空格开头的连续行合成一个 `CodeFence(None)` 块——正文剥掉 4 空格、`source` 留原始行，所以渲染是代码块、写回还是缩进写法，一个字节不变。只在「前一块是空行/文档开头」时成立，且首行长得像列表项（`- `、`1. `、`> `）时不当代码块，否则会把列表的嵌套续行吃掉。
  顺带修掉一个老 bug：围栏代码块的 `source` 里少了收尾的三个反引号，存一次文件就等于把代码块「打开」，后面的内容会被当成代码——现在解析时就补记上，`fenced_code_block_keeps_its_closing_fence_on_write_back` 盯着。

## 已知缺口

- 关窗确认层的「保存并关闭」在文档还没有路径时不会直接关，而是转去另存为——存完要再关一次。做成一键「另存为 → 关窗」需要一个临时状态位，暂时按前者处理。
- `Ctrl+O` 遇到脏文档只提示、不弹三选一确认层，需要先保存或先关窗放弃。
- 查找只有"下一个"，没有反向、没有区分大小写开关、不跨块显示周边上下文；关闭面板不会清空上次的查询串，但命中高亮只在面板打开时显示。
- 大纲侧栏不跟着正文滚动（标题多了要往下翻就看不到后面的小节），也不支持折叠/搜索标题；只有一级到三级的字号区分，更深的小节按三级算。
- 没有「最近打开」、没有拖拽打开文件、没有多标签。Ctrl+T 的主题不持久化（下次启动回浅色），字号固定 17px 不可调。
- 表格：单元格内不做行内解析（`**粗体**`、`` `代码` `` 会照原样显示），不折行（超宽压缩后截断加 `…`），跨单元格选区只能整块选（选区高亮按单块区间画，跨行的部分会连成一整条）。
- 只支持 `**` `*` `` ` `` `~~` 四种行内样式；链接支持行内式、引用式与裸地址，但**不支持**「同一段落里的多行标题式定义」（`[a]: url "标题"` 的标题部分被忽略）、也不支持把裸地址识别成 mailto / www 开头。
- 任务列表的点击只在本机验证到「几何命中 + 状态翻转 + 渲染」这三段：合成鼠标事件在这台机器上打不到 GPUI 窗口（`SetCursorPos` 与 `GetWindowRect` 的坐标虚拟化不一致），所以鼠标那段靠 `MARKDOCS_TOGGLE` 钩子截图、命中逻辑靠 `task_box_at` 单测覆盖。
- 图片只支持本地文件（相对路径按文档所在目录解析），网络图、GIF 动画、SVG 都不处理；不能拖拽缩放，alt 不会保存（编辑后再序列化会变成 `![](url)`）。行内图片的行高规则是固定阈值（1.6 倍行高），不做 baseline 的精确对齐——图片底边贴行底，而不是严格的字母基线。
- 代码块着色是词法级：多行字符串、宏、泛型嵌套这类上下文相关的东西不保证正确。
- `Ctrl+S` 的物理按键路径没在本机做过自动化验证（Windows 前台锁定，脚本抢不到焦点），但按键映射与"序列化 → 写盘"这条链路已由 `examples/roundtrip` 覆盖。

## GPUI 0.3.0 在本机编译的补丁

`gpui-macros` 用了未稳定的 `trim_prefix_suffix`，`gpui` 用了未稳定的 `std::mem::DropGuard`，所以
`vendor/` 下各拷一份打了补丁，走 `[patch.crates-io]`。等上游发版或上 nightly 就能删掉。## 路线图

后续功能规划、优先级与每项的落点见 [ROADMAP.md](ROADMAP.md)：P0 查找替换/列表语义/撤销粒度，P1 表格与结构语法，P2 大纲、主题、多标签，P3 公式与 Mermaid。
