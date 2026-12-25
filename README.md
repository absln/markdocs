# MarkDocs

**一个为中文写作打磨的、零依赖、秒开的 Markdown 编辑器。**

写给受不了"打开等三秒、中文标点断行难看、输入法一打字就跳"的人。你只管写：所见即所得，光标指哪改哪，Markdown 源文件原地读写、不产生第二份私有格式；一百万字的长文档里敲一个字，重排的只有那一个段落。

双击就能用，不需要装运行时、不需要账号、不需要联网。数据就是你磁盘上那些 `.md`，用别的编辑器打开、git 管理、网盘同步都照旧——MarkDocs 从不把你的文字锁进自己的格式里。

> 技术验证是手段，不是卖点。README 后半段会讲它怎么用 Rust + GPUI 扛住三件最难的事：文档模型与渲染分离、段落级排版缓存、UTF-8 / UTF-16 / 字素簇三套偏移量互转。功能现状见 [docs/FEATURE_SCOPE.md](docs/FEATURE_SCOPE.md)，基础架构见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

## 结构

```
crates/core/          编辑器内核库（可单测、可基准，20 万行级文档实测见文末）
  model.rs            Block / Run / Style / BlockKind / Document
  inline.rs           inline 语法解析、序列化、幽灵标记
  highlight.rs        代码块词法着色（关键字/字符串/注释/数字/类型）
  layout.rs           断行 + 段落高度缓存（Fenwick 前缀树）+ 中文排版微调
  offsets.rs          UTF-8 ↔ UTF-16 ↔ 字素簇
  editor.rs           光标、选区、输入、撤销、IME 组合
  cache.rs            解析缓存：路径 + 大小 + mtime → 块树（进程内 LRU，最多 8 份）
  math.rs             行间公式：LaTeX 子集解析 + TeX 盒子模型排版
  mermaid.rs          Mermaid flowchart 子集：解析 + 分层布局（不跑外部渲染器）
  import.rs           Word(.docx) / PDF / HTML → Markdown
  index.rs            项目索引、快速打开、双链解析、反链、改名保引用
  project.rs          project.md 项目根、图片按项目根解析
  export/             导出：HTML（export.rs 时代单文件，现为模块）
    book.rs             Book / Chapter / ExportBundle 模型（纯函数，零 FS）
    docx.rs / epub.rs / site.rs / print.rs   四种成书形态
    check.rs            导出前只读检查（断链 / 缺图 / 同名章 / 空章）
crates/app/           GPUI 视图层（Element + EntityInputHandler）
  main.rs             视图主体：状态、输入、动作、快捷键接线（约 3100 行）
  draw.rs             正文绘制：一帧的可见块计划（FramePlan）+ DocElement 的量宽与绘制
  render.rs           `impl Render`：整个窗口的组件树（菜单/标签/侧栏/状态栏的摆位）
  theme.rs            明暗主题、颜色与尺寸常量
  persist.rs          会话 / 最近打开 / 界面状态的落盘（纯文本行）
  tab.rs / nav.rs     标签状态与项目文件树
  palette.rs          快速打开、双链跳转、反链、改名浮层
  outline.rs          大纲面板（跟随滚动 + 过滤）
  drafts.rs           崩溃/误关的草稿兜底
  image.rs            图片解码（RGBA → BGRA）与缓存
  fonts.rs            字形宽度测量（把真实 advance 喂回内核）
  single.rs           单实例：回环端口转发打开请求
  assoc.rs            .md 文件关联（HKCU，含 UserChoice 检测）
  menu.rs             顶部菜单四组（文件/编辑/视图/导出）的条目、快捷键与动作表
  status.rs           状态栏文案：本篇字数 · 项目字数 · 已保存/未保存
  book_export.rs      成书组装（Book）与导出写盘（HTML/Word/EPUB/静态站/整书）
  util.rs             零碎工具函数
demo.md             功能演示：块级图片与加粗对照
demo-inline.md        功能演示：段落内与文字同 baseline 的行内图片
demo-links.md        功能演示：行内链接、幽灵方括号、Ctrl+点击
demo-heading.md      功能演示：标题折行不缩进 vs 正文续行缩进
demo-footnotes.md    功能演示：脚注上标 + 文末定义区
demo-code-indent.md  功能演示：四空格缩进代码块
demo-code-fold.md    功能演示：代码块语言标签条与折叠
demo-math.md         功能演示：行间公式（分式、根号、上下标、求和号）
demo-math-inline.md  功能演示：行内公式 `$…$`（与正文同基线、参与断行）
demo-mermaid.md      功能演示：Mermaid 流程图（TD / LR、菱形判断、带标签的边）
demo-nested.md       功能演示：四层嵌套列表（阶梯缩进 + 末级折行）
demo-nested-tasks.md 功能演示：嵌套任务列表与列表续段
demo-quote.md        功能演示：多层引用竖线 + www/mailto 裸地址
demo-table-rich.md   功能演示：表格格内的粗体/斜体/行内码/删除线与折行
demo-outline-long.md 功能演示：40 章长文，大纲跟随滚动与过滤（配 `MARKDOCS_SCROLL`）
demo-import.html     功能演示：HTML 导入（标题/列表/代码块/表格/引用/图片）
demo-pangu.md        功能演示：中西文间距对拍（该有空隙 / 不该有空隙 / 光标对拍 / 表格不参与）
demo-pangu-lines.md  功能演示：中西文间距的短版对拍照（一屏内看全四行混排）
demo-punct.md        功能演示：标点挤压对拍（正文压、表格与行内代码不压）
demo-icon.png         72×24 的小图标，专为演示"和文字同一行"准备
make-demo-office.ps1  用本机 Word 生成 demo-import.docx / .pdf（中文正文、列表、表格、图片）
shot.ps1              抓窗口截图的小脚本（PrintWindow + 高 DPI 感知，debug 与 release 包都能抓）
shot-browser.ps1      抓任意进程主窗口（给"导出的 HTML 在浏览器里长什么样"取证）
package.ps1           打 Windows 发布包：release 构建 → dist\MarkDocs-<版本>-win64\ → zip
markdocs-*.png        验证截图：一张对应一个功能点，README 里按文件名点名引用
```

源码仓库：`D:\dev\MarkDocs`。

## 快捷键

| 键 | 动作 |
| --- | --- |
| `Ctrl+S` | 保存（未命名文档会转成「另存为」） |
| `Ctrl+Shift+S` | 另存为，写成功后当前文档指向新文件 |
| `Ctrl+O` | 打开 .md / .docx / .pdf / .html（非 Markdown 会自动转成 Markdown） |
| `Ctrl+Z` / `Ctrl+Shift+Z` | 撤销 / 重做 |
| `Ctrl+B` | 加粗 |
| `Ctrl+/` | 源码模式：整篇显示 Markdown 原文，改完再按一次回到渲染（光标位置跟着走）；回车会按当前行续 `- ` / `4. ` / `> ` 前缀 |
| （无快捷键） | 打字即渲染：`**粗体**` 收尾停手 400ms、或光标挪到别的段落，星号立刻收成样式；段首敲 `# ` / `- ` / `> ` 直接变成标题 / 列表 / 引用 |
| `Ctrl+A` | 全选 |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | 复制 / 剪切 / 粘贴（复制出去同时带 Markdown 原文和 HTML 味道，粘进 Word 保留标题与列表；粘贴优先认 HTML，从网页粘过来能还原结构） |
| `Ctrl+Shift+V` | 粘贴为纯文本（不解析 Markdown，也不认 HTML） |
| `Ctrl+Shift+C` | 复制为 Markdown 原文（菜单里另有「复制为 HTML」） |
| `Ctrl+V` 粘图片 | 截图直接粘进正文：图落到 `<文档名>.assets/pasted-<时间>.png` 并插好 `![]()`（BMP 自动转 PNG；未保存的文档先保存再粘） |
| `Ctrl+I` / `Ctrl+Shift+\`` / `Alt+Shift+5` | 斜体 / 行内代码 / 删除线 |
| `Ctrl+K` | 插入链接：有选中文字就变 `[文字](url)` 并把 `url` 选中，直接打字替换 |
| `Ctrl+1`…`Ctrl+6` / `Ctrl+Alt+0` | 一~六级标题 / 变回普通段落 |
| `Ctrl+Alt+=` / `Ctrl+Alt+-` | 标题升一级 / 降一级（`Ctrl+=` `Ctrl+-` 已被字号占用，故加 Alt） |
| `Ctrl+\` | 清除格式（行内样式 + 标题级别） |
| `Ctrl+D` / `Ctrl+L` / `Ctrl+E` / `Ctrl+Alt+P` | 选中当前词 / 当前行 / 同一样式的那一段 / 整段 |
| `Alt+↑` / `Alt+↓` | 整段上移 / 下移一格（空行原地不动） |
| `（自动）` | 自动配对：敲 `(` `[` `{` `（` `「` `“` 等自动补右符并把光标夹中间；光标停在右符前再敲它会跳过；退格删空的一对一次删两个 |
| `Tab` / `Shift+Tab` | 插入 / 退掉 4 个空格缩进（在表格里 `Tab` 是跳到下一格） |
| `Ctrl+Shift+O` | 开关左侧「内容大纲」标签（点标题跳到那一节，高亮跟随正文滚动） |
| 点顶栏「项目 · 书名」 / 侧栏「收起」 | 开关左侧这一栏（项目树与内容大纲共用一栏，两个标签切换；项目根以 `.git` 为依据向上探测，没有 `.git` 才看 `project.md`） |
| `Ctrl+Shift+L` | 大纲过滤输入态（打字只筛标题，`Esc` 退出） |
| `Home` / `End` | 智能行首 / 行尾：先到当前折行的两端，再按一次到段落两端 |
| `Ctrl+点击链接` | 用系统浏览器打开 |
| `Ctrl+点击脚注上标` | 跳到文末对应的脚注定义 |
| `Ctrl+T` | 明暗主题切换 |
| 点代码块左上语言名 | 换语言（17 种，`json`/`sql` 这类也记得住） |
| 点代码块头部 | 折叠 / 展开（折叠后显示`语言 · N 行`） |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | 字号变大 / 变小 / 回到 17px |
| `Ctrl+F` | 查找（输入即定位，`Enter` 下一个，`Esc` 关闭） |
| `Ctrl+H` | 替换：`Tab` 在「查找」「替换为」之间切换，`Enter` 替换当前，`Ctrl+Enter` 全部替换（整篇一条撤销）；面板上的作用范围开关可切到「整个项目」 |
| `Ctrl+Shift+H` | 整个项目中替换：按文件分组列出命中（`↑↓` 选行、`Enter` 勾/取消、点行也行），`Ctrl+Enter` 把勾上的写盘（先备份到 `%APPDATA%\MarkDocs\backup\`，写前校验文件没被外部改过） |
| `Ctrl+P` | 快速打开：整个项目的 `.md` 建索引，输入文件名/标题/正文即时筛，`↑↓` 选、`Enter` 打开 |
| `Ctrl+点击 [[双链]]` | 跳到那篇笔记（紫=唯一命中、红=断链或重名、蓝=普通链接） |
| `Ctrl+Shift+I` | 反链面板：谁用 `[[本文]]` 指过来（文件名 + 行号 + 原文片段），`↑↓` 选、`Enter` 跳、`Esc` 关 |
| `Ctrl+Shift+M` | 重命名当前文件：先落盘，再改文件名，并把全库 `[[旧名]]` 与 `[文字](旧名.md)` 一起改掉（保留别名、目录、`#锚点`；代码块与行内代码不动） |
| 点右下角「反馈」 | 用默认邮件客户端写一封反馈信（不上报任何数据） |
| `Ctrl+Shift+E` | 导出 HTML（存到当前文档同名 .html） |
| `Ctrl+Shift+B` | 导出面板：当前文档 HTML / Word(.docx) / PDF，整个项目 HTML / Word(.docx) / PDF / EPUB / 静态网站（按项目整书导出，不改写源 .md；PDF 由系统里的 Edge / Chrome 无头打印直接出 `.pdf`） |
| 顶部菜单栏 | 文件 / 编辑 / 视图 三组下拉（导出是文件菜单下的「导出当前文档 ▸ / 导出整个项目 ▸」）；右侧显示当前项目的书名，点击开关项目导航 |
| `Ctrl+N` / `Ctrl+W` | 新建标签 / 关掉当前标签（脏标签会被拦下）；标签也能用鼠标中键点掉 |
| 拖侧栏右沿 | 项目导航 / 大纲的宽度可拖（150–480），下次启动按最后一次的宽度还原 |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 循环切换标签 |
| `F8` / `F9` / `Ctrl+Shift+Enter` | 专注模式（光标所在段之外压淡）/ 打字机模式（换段自动滚到视口正中）/ 禅模式（收掉标签条、侧栏、状态栏，只留正文） |
| `F11` | 全屏 |
| 拖文件进窗口 | 打开那个 .md |
| 光标点进公式块 | 退回显示 LaTeX 源码，移开变回公式 |
| 光标点进 ` ```mermaid ` 块 | 退回显示图源码（带头部条），移开变回图 |
| `Ctrl+,` | 打开设置窗（快捷键页里点一下键位，再按新组合就改好了；Esc 取消、冲突当场提示、每行 `↺` 恢复默认） |

**键位可以自己改**：设置 → 快捷键，点某一行的键位进入录制态，按下新的组合即可生效（菜单右侧的提示同步更新）。
每个动作只绑一个键，不做备选键；改过的存 `%APPDATA%\MarkDocs\keymap.txt`（`动作id=键` 一行一条，删掉那行即回默认）。
方向键、回车、Tab、Esc 这类结构键不开放改键。

## 运行

```powershell
cargo run -p markdocs-app                     # 空白文档（MARKDOCS_SAMPLE=1 才加载示例稿）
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
cargo run -p markdocs-app -- .\demo-math.md       # 行间公式：分式、根号、求和号
cargo run -p markdocs-app -- .\demo-mermaid.md    # Mermaid 流程图：分层布局、箭头、边标签
$env:MARKDOCS_OUTLINE=1; cargo run -p markdocs-app -- .\README.md  # 左侧大纲侧栏
$env:MARKDOCS_OUTLINE='1'; $env:MARKDOCS_SCROLL='4200'; cargo run -p markdocs-app -- .\demo-outline-long.md   # 大纲跟随正文滚
$env:MARKDOCS_OUTLINE='1'; $env:MARKDOCS_OUTLINE_FILTER='第 3'; cargo run -p markdocs-app -- .\demo-outline-long.md  # 大纲过滤
$env:MARKDOCS_TABS='demo-table.md,demo-footnotes.md'; cargo run -p markdocs-app -- .\demo.md   # 标签栏（每格带 ×，可拖拽重排）
cargo run -p markdocs-app                        # 不带文件：直接进空白文档，Ctrl+Shift+R 看最近打开

# 打发布包（release + strip → dist\MarkDocs-<版本>-win64.zip）
.\package.ps1
.\package.ps1 -Register                           # 打完顺手把 .md 关联指向新包

# 发版：改 Cargo.toml 版本 + CHANGELOG → 提交 → 打标签推上去，CI 自动出包发 Release
#   流程与自更新约定见 docs\RELEASE.md

# 装成「双击 .md 就能用」
.\target\release\markdocs-app.exe --register     # 把 .md 关联到本程序（写 HKCU，不需要管理员）
.\target\release\markdocs-app.exe --unregister   # 还原成关联前的样子（会先把原关联备份下来）
cargo test -p markdocs-core
cargo run --release --example bench -p markdocs-core
cargo run --release --example cachebench -p markdocs-core   # 解析缓存实测（不给参数就自己造百万字文档）

# 验证用的小工具（example，都在 crates/core/examples/）
cargo run -p markdocs-core --example roundtrip -- README.md   # 改一块再写回，看哪些行变了
cargo run -p markdocs-core --example lines -- "一段文字" 604    # 看这段在给定宽度下怎么断行
cargo run -p markdocs-core --example pieces -- demo-inline.md 2 # 看某块每行的片段（文本/图片）和 x 偏移
cargo run -p markdocs-core --example blocks -- demo-ime.md      # 打出每一块的序号（MARKDOCS_CARET 该填几）
cargo run -p markdocs-core --example mathdump                  # 把公式排版的每个字形/横线坐标打出来
cargo run -p markdocs-core --example diagram -- demo-mermaid.md # 把流程图的节点/边/标签坐标打出来
cargo run -p markdocs-core --example tables -- demo-table.md     # 表格：网格是否解析出来 + 二维几何
cargo run -p markdocs-core --example links -- demo-links.md      # 行内/引用式链接与脚注的解析结果
cargo run -p markdocs-core --example pangu -- demo-pangu.md      # 中西文间距：每处空隙的宽度
cargo run -p markdocs-core --example import -- demo-import.docx  # 导入管线：中间 Markdown 与素材清单
cargo run -p markdocs-core --example indexbench -- D:\dev\mdwiki-demo  # 建索引耗时（快速打开/双链）
cargo run -p markdocs-core --example export_demo -- out.html demo.md   # 直接看导出 HTML 的样子
```

调试光标位置（用来给"图片后面的光标"这类抢不到前台的场景截图取证）：

```powershell
$env:MARKDOCS_CARET="2:25"; .\target\debug\markdocs-app.exe .\demo-inline.md
```

另一个调试入口 `MARKDOCS_DIRTY=1` 让文档一启动就带脏标记，用来验证关窗确认层（正常路径要真敲键盘才会变脏）。

`MARKDOCS_FIND="加粗"` 让查找面板一启动就是打开状态并停在第 1 个命中，用来截图取证（合成按键抢不到前台，触发不了 `Ctrl+F`）。`MARKDOCS_PALETTE="索引"` 同理：启动即打开 `Ctrl+P` 面板并预置过滤词。`MARKDOCS_REPLACE="查找串|替换串"` 启动即打开替换面板。

`MARKDOCS_TOGGLE="2,4"` 启动即翻转这几块任务项的勾选状态，用来给勾选框渲染截图；它顺手把 `saved_rev` 对齐，所以截图里不会出现脏标记。

`MARKDOCS_RECENT=1` 让「不带文件启动」也把最近打开浮层摆出来（默认是空白文档，截图要拍这张列表时才需要它）；`MARKDOCS_SAMPLE=1` 加载内置示例稿；`MARKDOCS_RECENT_FILE=<路径>` 把最近列表指到别处（单测就是靠它不碰用户真实的那份）。

`MARKDOCS_SAVE=1` 启动后立刻保存一次（`Ctrl+S` 的物理按键路径在本机抢不到前台），用来验「打开 docx 后落成同名 .md」这条路。

`MARKDOCS_OUTLINE_FILTER="第 3"` 启动即带着过滤词把大纲摆出来（`Ctrl+Shift+L` 的打字路径同样抢不到前台），配上 `MARKDOCS_SCROLL` 就能一张图里同时看到「跟随滚动」和「过滤」。标签的 `×` 与拖拽重排只有点击/拖动入口，所以靠 `MARKDOCS_TABS` 造出多标签后看渲染，逻辑由 `outline_filter_follow_and_scroll` 那类纯函数单测兜住。
`MARKDOCS_EXPORT=<路径>` 启动就按 `Ctrl+Shift+E` 那条路导出一份 HTML（另存为对话框没法自动确认，所以绕开 prompt 直接写盘）。
`MARKDOCS_EXPORT_BOOK=<目录>` 启动即按项目整书导出全部四种形态到 `目录/{html,docx,epub,site}`，结果写进状态栏（导出面板的选择路径对话框同样没法自动确认，所以用钩子绕开）。
`MARKDOCS_EXPORT_PANEL=1` 启动即把导出面板摆出来（截图用）；`MARKDOCS_ABOUT=1` 摆出「关于」面板（版本 + 快捷键一览）；`MARKDOCS_MENU="file|edit|view|export"` 启动即展开对应菜单下拉；`MARKDOCS_NAV=0` 启动即收起左侧项目导航（默认展开）。
`MARKDOCS_INSTANCE_PORT=<端口>` 改单实例回环端口（默认 47823）：同一个 worktree 里另跑实例截图、或两个 worktree 同时调试时不会互相转发文件而退出。

`MARKDOCS_BACKLINKS=1` 启动即打开反链面板（`Ctrl+Shift+I` 的物理按键路径抢不到前台）；`MARKDOCS_RENAME=1` 启动即摆出改名浮层（`Ctrl+Shift+M` 同理，且浮层里那行「会改写 N 处引用」需要索引已就绪，钩子会先同步建索引）；`MARKDOCS_PANGU=0` 关掉中西文自动间距（对照截图用：开/关各拍一张就能看出空隙差别，仓库根的 `demo-pangu-lines.md` 就是为此准备的短稿）；`MARKDOCS_PUNCT=0` 关掉全角标点挤压（`demo-punct.md` 是它的对拍稿）。

`MARKDOCS_FONT=21` 指定启动字号、`MARKDOCS_ZOOM="+4"` 启动后走一遍缩放动作（`Ctrl+=` 在本机抢不到前台）、`MARKDOCS_UI_FILE=<路径>` 把主题/字号那份状态指到别处（单测就靠它不碰用户真实的那份）。

`MARKDOCS_IME="zhong"` 启动即进入输入法组合态（拼音还没上屏），`MARKDOCS_ESC=1` 启动后按一次 Esc。本机既敲不进真拼音、也调不动系统输入法，这两个钩子是组合态唯一的取证手段。

`MARKDOCS_NO_RESTORE=1` 关掉「启动恢复上次标签」，`MARKDOCS_SESSION_FILE=<路径>` 把会话文件指到别处——截图取证时不带别人的历史、单测不碰真实那份。
项目会话单独一份（按 `project.md` 所在目录的 FNV-1a 哈希存到 `%APPDATA%\MarkDocs\projects\<hash>.txt`）：在项目里打开文件后，下次启动会把这个项目上次开着的标签一并恢复；`MARKDOCS_SESSION_DIR=<目录>` 把项目会话目录指到别处（单测用）。

`MARKDOCS_GOTO="12000"` 启动就跳到第 N 块并滚到视口顶，用来验大文档（首屏 + 后台补齐）的跳转定位。
`MARKDOCS_SCROLL="980"` 启动后直接滚一段（滚轮、拖动滚动条都抢不到前台，要截第二屏、第三屏只能这样取证）。

多标签的三个人工入口也都留了调试钩子（点标签栏、按 Ctrl+W 需要真实鼠标键盘，合成事件在本机打不到 GPUI 窗口）：`MARKDOCS_TABS="a.md,b.md"` 额外开成标签、`MARKDOCS_ACTIVE=0` 启动后切到第 N 个、`MARKDOCS_CLOSE=1` 启动后关掉当前标签。

代码块那两个「只能点」的入口同理：`MARKDOCS_FOLD="4,6"` 启动即折叠这些块、`MARKDOCS_LANG="4=sql,6=rust"` 启动即换语言（`4=-` 表示去掉语言）、`MARKDOCS_LANG_MENU=4` 把语言面板摆出来。

截图（`shot.ps1` 用 `SetProcessDPIAware` + `PrintWindow` 抓窗口，绕开高 DPI 下 `GetWindowRect` 返回虚拟化尺寸的问题；多个 worktree 同时开着 app 时优先挑本脚本所在目录那份可执行文件的进程）：

```powershell
& pwsh -NoProfile -File .\shot.ps1            # 只截图，输出 shot-saved.png
& pwsh -NoProfile -File .\shot.ps1 -Typing    # 额外注入 "abc" 和 Ctrl+S，验证脏标记
& pwsh -NoProfile -File .\shot.ps1 -Close     # 发 WM_CLOSE，验证未保存时的确认层
```

## 基准（release，100 万字符 / 46792 块）

| 操作 | 耗时 |
| --- | --- |
| 打开（解析 + 首屏排版，其余排队） | 25.05 ms（改之前 48.26 ms） |
| 后台补排全文 | 20.84 ms，按 1 ms/帧预算分 21 帧 |
| 输入 1 字符（含视口重建） | P50 0.0035 ms / P95 0.0058 ms |
| 退格 | P50 0.0034 ms |
| 回车切分块 | 0.7294 ms |
| 滚动（含滚到底时的追排） | P50 0.0004 ms |
| 改宽度（拖窗口一帧） | 0.0326 ms（改之前 10.5 ms，等于同步全排一次） |

对照全量重排 9.07 ms，单字符编辑提速约 **2600×**。

再开一次同一份文件（解析缓存命中）**8.93 ms**，比重新解析那版的 31.33 ms 快 3.5 倍；首次打开多花约 10 ms 把块树存进缓存。这份数据来自 `examples/cachebench`（100 万字符 / 55914 块，release）。

发布产物：`cargo build --release` 得到单个 `target/release/markdocs-app.exe`，**14.55 MB**，没有附带的 DLL、不需要运行时，拷到别的机器双击就能开。

## 为什么能这么快

- 每次输入只脏化一个块，`LayoutCache` 只重排它，高度差通过 Fenwick 前缀树 `O(log n)` 更新，`y_of` 也是 `O(log n)`。
- 视口查询只返回可见块，不遍历文档。
- **大文档不在打开时排全篇**：块数超过 `LAZY_LAYOUT_BLOCKS`（2000）就只排「首屏 + 上下各一屏」，剩下的进排队表，视图层每帧给 1 ms 预算补（`Editor::warm`），十几帧补齐。百万字文档打开从 48 ms 降到 25 ms，而首帧内容一毫秒都不用等。
- **改宽度/字号不再同步重排**：`set_max_width` / `set_font_size` 只把整篇标脏 + 入队，高度表先沿用旧值（滚动条不跳），精确高度照样由 `warm` 补。四万多个 `Arc<ParaLayout>` 一次性 drop 要 10 ms，所以判据用「整篇过期」标志、重排时就地换掉旧值，析构成本摊到每块。
- 跳转（大纲、脚注、查找、`MARKDOCS_GOTO`）前先 `ensure_laid_out(块号)`：未排块高度是 0，不补就会把「跳到文档末尾」算成「跳到开头」。
- 排版用的字符宽度来自 GPUI 真实字形度量：把所有出现的字符排序去重拼成一串、只 shape 一次，用 `x_for_index` 的差值反推每个字符的推进宽度，喂回核心 `Metrics.measure`，所以核心算出来的断行和屏幕上的完全一致。
- **重开同一份文件不再重新解析**：`cache.rs` 记「路径 + 字节数 + mtime」到块树的映射，进程内 LRU 最多 8 份。键里带 mtime 而不是内容哈希——算全量哈希本身的代价就和解析差不多，而保存后 mtime 必然变，失效判据足够准。命中时 `Document::from_blocks` 把 `next_id` 接到最大 id 之后，新建块不会和缓存里的块撞号。局限如实写在文档里：**只在当前进程内有效**，重启后第一次打开还是走完整解析。
- **图片逐帧解码**：一屏十几张图时，一次全解会把首帧拖到几百毫秒。现在 `prepaint` 每帧只给 1 张的解码额度（`IMAGE_DECODE_PER_FRAME`），放不下的进 `image_pending` 队列、结束时清空并 `cx.notify()` 让下一帧继续解一张。版面高度用的是文件头里的原始像素尺寸，和解码无关，所以图和占位不会「跳」。

## 已经做到

- **字号可调 + 界面状态持久化**：`Ctrl+=` / `Ctrl+-` / `Ctrl+0` 在 12–32px 之间调正文尺寸，主题和字号一起写进 `%APPDATA%\MarkDocs\ui.txt`（`dark=1`、`font=21` 两行，同样不引 serde），下次启动自动恢复。
  字号用全局 `FONT_PX`（和 `th()` 取色同一套思路）而不是往下传参数：它要串进行高、光标高、上下标、表格行高、大纲行高、`shape_line` 的 `px(...)` 十几个位置，一个个传不但吵，还必然漏一处——表现就是「改了字号，一半是新的、一半是旧的」。
  字宽只在 17px 下用 `shape_line` 量过一次，之后按 `fs()/17` 线性缩放：字体推进宽度和 ppem 基本成正比，省掉每次改字号重新 shape 整个字符集。
  真正影响排版的是 `LayoutCache::set_font_size`——它清空块缓存并按新字号重建高度表（和 `set_max_width` 同一套），所以断行位置、表格列宽、块高全都跟着变；**所有标签页都要重排**，不只是当前这个，否则切回旧标签会看到「行距是旧的、光标却按新字号线走」。
- **明暗主题**：整套配色收进 `Theme`（26 个字段：正文、幽灵标记、代码、词法 token、表格、大纲、状态栏、遮罩……），`LIGHT` / `DARK` 两张常量表，渲染时统一走 `th()` 取色，`Ctrl+T` 翻转一个 `AtomicBool` 就换肤——不碰文档、不碰排版，下一次绘制全部跟着变。
  一个坑：正文颜色原来取自 `window.text_style().color`（窗口默认色，恒为深灰），深色主题下标题仍是黑的，改成显式取 `th().text`。`MARKDOCS_DARK=1` 可以深色启动（截图用）；不带它时沿用 `ui.txt` 里上次的选择。

- 光标处语法显形：光标落在某块时，`# `、`**`、`` ` ``、`~~` 这些标记以灰字插回原位置，光标移走就消失。
  实现方式是给每块生成一份"显示串 + 源字节↔显示字节映射"，排版、光标、选区都在显示坐标系里算，再映射回源字节。
- 代码块有灰底 + Consolas 等宽字体，行内代码有浅底和细下划线。
- **代码块标签条 + 折叠**：每个代码块顶上多一行高一类的头部条（`ParaLayout.header`），左边是语言名、右边是折叠角标。点语言名弹出 17 种语言的小面板；点头部其余位置折叠，折叠后标签变成 `rust · 9 行`、块只剩这一条。
  两处设计值得记：**语言名单独存 `Block.fence_info`**——`Lang` 只有 5 档（rust/js/python/sh/other），`json`/`sql`/`go` 全落在 other 里，只靠它写回会把语言名吃掉；**折叠只改排版不改模型**，`LayoutCache` 记一份按 `Block.id` 的折叠集合，折叠的块 `layout_block_folded` 只返回头部高度、不给文本行，所以「折叠→展开」不碰文本、不碰偏移量、不影响写回文件，撤销栈里也不会多出一堆无意义的记录。
  联动的一条硬规矩：**光标走进折叠块就地展开**。折叠的块没有文本行，字打进去就是打进看不见的地方，这类 bug 最难查，所以 `set_caret` 里直接展开；反过来光标在块里时拒绝折叠（状态栏说一句「先移开再折叠」）。
- 列表符号 `•`、有序编号 `1.`、引用竖线 `▌` 作为左侧装饰绘制，不参与文本偏移。
- `Ctrl+S` 写回原文件：没编辑过的块按 `Block.source` 原样写回，只重写真正改动的那块；状态栏显示保存路径。
- 未保存标记：`Editor.revision` 每次改动 +1，视图层拿它和"上次保存时的值"比对，不需要每敲一个字就序列化全文再比字符串。脏的时候标题栏出现 `●`、右下角变成橙色的 `● 未保存 · Ctrl+S 保存`。
- 代码块词法着色：`highlight.rs` 做一遍轻量扫描（关键字 / 字符串 / 注释 / 数字 / 类型），覆盖 Rust、JS、Python、Shell，按 token 切成多段 `TextRun` 交给 GPUI。不是精确语法分析，接 tree-sitter 只需替换这一个函数。
- 折行续行悬挂缩进：`Metrics.continuation_indent` 是排版参数而不是绘制偏移——续行缩进会吃掉可用宽度、影响断行位置，所以必须在 `layout_block` 里算，视图层只是把这一行的绘制起点右移同样的量。代码块不缩进。
- **块级图片**：`![alt](path)` 独占一行时解析成 `BlockKind::Image`，`text` 存 URL、原始行留在 `source` 里。核心只认"原始像素尺寸"这一个数字（由宿主读文件头填进 `Block.image`），据此算保持比例的显示尺寸：宽度取 `min(版心, 原宽)`，高度如实计入块高。核心不认识图片格式，换任何解码器都不用改排版代码。
- **图片是一个字符**：段落中间出现的 `![alt](url)` 不单独成块，而是把 `U+FFFC`（对象替换字符）写进 `text`，URL 和尺寸挂在旁表 `Block.images` 里。偏移量（UTF-8/UTF-16/字素簇）、光标、选区、撤销因此全部沿用原有逻辑——图片在文本里始终"占一个字符"，不需要第二套坐标系统。序列化时把 `U+FFFC` 还原成 `![alt](url)`（alt 暂未存模型，还原成空 alt）。
- **中文排版微调**（两项，都可以关）：中西文之间自动留 0.16em 空隙（盘古之白），全角收尾标点（`，。、；：！？）》」`）压掉 0.25em。
  两者都不是"画的时候缩一下"，而是**改推进宽度**：`Metrics::advance` 把字宽 + 空隙 − 挤压一次算清，量宽、折行、光标、选区、命中测试全部走它，才不会出现"字在这里、光标在那里"。
  真正的视觉落地靠**断开文本片段**：空隙断在后一个字之前、挤压断在标点之后，新片段在自己的 x 处起画，x 已经含了这笔账。只用 `char_width` 加减而不切片段是没用的——`shape_line` 会按字体自带的全角推进把后一个字摆回原位。
  0.25em 这个数是实拍定的：先按"压到半宽"写，截图里标点几乎贴住下一个字，收到 0.25em 才既看得出来又不挤。表格单元格与行内代码一律不参与（整格一次成形 / 代码要按原样对齐），`Metrics::without_pangu()` 同时关掉这两项。
- **行内对象与文字同 baseline 混排**：一行由若干 `Piece` 组成——`Piece::Text { start, end, x }` 和 `Piece::Image { pos, x, w, h }`，每段自带自己的 x 偏移。排版时图片的显示宽高算好后参与行宽累计：小图（放得下、且高度不超过 1.6 倍行高）跟文字挤在同一行、按行底对齐；放不下或太高的图退回"独占一行"，和浏览器遇到大图的行为一致。绘制时逐段 `shape_line` 再各自 `paint` 到自己的 x 上——`shape_line` 不能把 `U+FFFC` 当字形排（GPUI 遇到未知码点会画豆腐块），所以一行必须切成多段来 shape。光标、选区、命中测试都按片段找位置：落在文本段里就 `x_for_index`，落在图片上就取图片左右沿。
  排版上的代价是 `Line` 不再等高：多了 `h` 和 `pieces` 两个字段，块高改成逐行累加，命中测试也从"除法找行"改成"累计高度找行"。这是 inline object 真正的成本所在，比"把图画上去"难的那部分。
- **图片位置跟着编辑走**：图片在模型里只是一个 `U+FFFC`，位置不会自己漂移，所以每次编辑都要维护 `Block.images` 的偏移——插入文本后续图片右移、删除区间内的图片随之丢弃、回车切块时后半段图片整体迁到新块、退格并块时图片按前块长度平移。不维护的后果是"在图片前面打一个字，保存后文件里图片变成一个裸控制字符"（这条有单测兜着：`typing_before_inline_image_keeps_it_serializable`）。
- **真加粗**：`msyh.ttc` 里只有常规字面，所以启动时额外把 `msyhbd.ttc` 也注册进文本系统，`FontWeight::BOLD` 才能拿到真粗体。`demo.md` 里留了粗体与常规的对照段。
- **行内链接**：`[文字](地址)`、`[文字](地址 "title")`、引用式 `[文字][标签]`、裸地址（`https://…` / `www.…` / `mailto:…`）统一解析成旁表 `Block.links: Vec<InlineLink { start, end, href, kind }>`。链接和图片不一样——链接里的文字就是普通文本，只是多一张区间表，偏移量、字素簇、撤销全都不用第二套坐标。
  `kind` 记的是**书写形式**（`Inline` / `Reference(标签)` / `Bare`）：序列化时按原样吐回去，不会因为你改了同一段里的一个字就把 `[t][a]` 改写成 `[t](url)`；裸地址本来就在文本里，序列化时一个标记都不加。
  `www.example.com` 的可见文字保持原样，`href` 补成 `https://www.example.com`——显示和打开是两件事，扫描函数直接返回 `(显示文字, href, 消耗字节)` 三元组。
  引用式的标签存在 `collect_defs` 的文档级表里（标签小写、大小写不敏感），解析前先扫一遍全篇——所以定义可以写在文末、可以被多处引用；查不到的标签原样留成文字，不会变成死链。
  定义行 `[a]: url` 是**可见之外**的东西：它是一个 `BlockKind::LinkDef` 块，排版高度 0、不绘制，但原文留在 `source` 里所以能一字节不差写回；写回时它两侧也不补空行（否则每存一次就多几个空行）。光标上下穿行会跳过它。
  绘制时按链接边界把 `TextRun` 再切一遍（这一步曾经悄悄失效：普通样式段一口气吞掉整段文字，段里的链接永远轮不到染色，界面表现为链接全是黑字——现在有回归测试 `link_inside_plain_segment_gets_its_own_run` 盯着），链接文字染成 `0x1a73e8` 并加下划线；整个 `[文字](地址)` 在源文件里长度没变，但显示串里只剩文字，靠的还是那套"显示串 ↔ 源字节"双向映射。
  光标落在链接里时，两侧方括号以灰字现形标出范围，`Ctrl+点击` 用系统浏览器打开（只放行 `http/https/mailto`，其余一律拒绝并写进状态栏）。目标地址不进正文、只显示在右下角状态栏——地址是模型字段而不是文本，现出来也改不了，而当成 ghost 插进正文会顶穿版心（40 字符的 URL 足以把一行撑爆）。
  链接位置同样要跟着编辑维护：插在链接前整体平移、插在内部撑长区间、整段删掉就丢弃、被编辑切到就收缩，回车切块时把链接切成两段。单测覆盖 `typing_inside_link_grows_it` / `typing_before_link_shifts_it` / `deleting_link_text_drops_the_span` / `enter_splits_link_into_two` / `broken_link_syntax_falls_back_to_plain_text` / `link_ghost_markers_show_brackets`。
- 状态栏是正文下方独立的一行（不是浮层）：正文区 `flex_1` 占满剩余高度，状态栏通栏不透明，读长链接提示时不会和正文糊在一起。
- **文件管理**：`Ctrl+O` / `Ctrl+Shift+S` 走 GPUI 内置的 `cx.prompt_for_paths` 与 `cx.prompt_for_new_path`（Windows 侧就是 `IFileOpenDialog` / `IFileSaveDialog`，不用自己写 COM）。对话框是异步的：`cx.spawn_in(window, …)` 等 `oneshot` 回来，再 `update_in` 回到视图线程改状态，等待期间界面照常绘制。打开新文件会重新测字宽、重建文档并清掉图片缓存；另存为成功后当前文档改指新路径，`base_dir` 跟着换，相对路径图片才不会指向旧目录。
- **最近打开与拖拽打开**：打开过的文件记在 `%APPDATA%\MarkDocs\recent.txt`（一行一个绝对路径，最多 8 条，新的在前，同一文件再打开只是挪到最前）。存成纯文本行而不是 JSON：这里没有 serde，路径里的反斜杠/引号/中文手写转义一错就把整张表读坏，行格式不会错。
  不带文件启动、且表非空时直接弹「最近打开」浮层（点一行打开，`Ctrl+Shift+R` 或点空白处收起）；从资源管理器把 `.md` 拖进窗口走 `on_drop::<ExternalPaths>`，同样落到 `open_path`。
  三条入口（`Ctrl+O` / 最近列表 / 拖拽）共用同一个 `open_path`：脏文档一律先拦下，读盘、重建编辑器、清图片缓存、记 title_cache、更新最近列表都在这一处。
  列表读入时会丢掉已经不存在的文件，避免点一行报"读取失败"占着位置。
- **导出 HTML**：`Ctrl+Shift+E` 把当前文档导成一份独立 HTML（`crates/core/src/export.rs`，`to_html` / `body_html`）。
  它**直接走模型**而不是「转回 Markdown 再交给某个 md 库」：模型里已经有解析好的行内样式（`runs`）、链接表、脚注表、表格网格，映射到 HTML 元素是纯翻译，没有第二次解析，也不会因为重新解析而丢细节。
  行内的切段方式和排版层同源——把「样式变化点 + 链接边界 + 图片/脚注对象」一起取成边界集合，段内样式和链接都恒定，所以顺序拼接即可，不需要维护标签栈。图片换成 `<img>`、脚注引用换成 `<a href="#fn-1">`、定义行换成带 `id` 的 `.footnote` 块，`LinkDef` 直接丢弃（它不该出现在成品里），正文里的 `<script>` 一律转义。
  相邻列表块合并成一个 `<ul>`/`<ol>`（`- ` 和 `1.` 交界处换标签），表格按 `aligns` 落 `text-align`。
  单元格里的 `**粗**`、`` `码` `` 会在导出时就地跑一遍行内解析——模型只存 TSV 原文、没有单元格级样式表，不这么做表格里就会留一堆原始标记。这个取舍只在导出这一侧，编辑时的表格仍然是纯 TSV。
  导出的 HTML 自带一套简洁样式（含 `prefers-color-scheme: dark`），单文件、无外链、能直接发给别人看；样例见 `markdocs-export.html` 和浏览器里的样子 `markdocs-export-browser.png`。
  顺带修掉一个真 bug：`Editor::from_markdown` 漏拷 `Block.footnotes`，脚注上标于是成了「没有来源的孤立字符」（视图层自己另拷一份，所以界面上看不出来，只有纯 core 路径和导出会中招）。
- **多标签**：`tabs: Vec<Option<Doc>>`，**当前活动那格存 `None`**——它的状态仍然躺在 `MarkDocs` 那些老字段里（`editor` / `path` / `saved_rev` / `base_dir`）。切换标签就是把活动状态整体搬回旧格子、再从目标格子搬出来接管：全程 `std::mem::replace`，**没有一次 clone**，所以标签里的文档再大也不会有拷贝开销。
  这么设计的直接好处是 `Editor` 一行没改、所有编辑代码（光标、撤销、输入法、表格、脚注……）也不用动——它们继续读 `self.editor`，多标签对它们完全透明。滚动位置、光标、撤销栈都装在 `Editor` 里，切回来自然还在原处；顺手清掉图片缓存和查找状态（那两份东西跟具体文档绑定）。
  `Ctrl+N` 新建、`Ctrl+W` 关闭（脏标签拦下、最后一个标签换成空白文档而不是关窗）、`Ctrl+Tab` / `Ctrl+Shift+Tab` 循环切换；标签栏只在两个以上标签时出现，活动标签顶部压一条强调色。
  每个标签自带 `×`：只关那一格（后台格脏就拦住并提示，不会静悄悄丢改动），点击时 `cx.stop_propagation()` 免得顺手切到那一格；关掉后台格之后按「唯一那个 `None`」重新认领 `active_tab`，索引跟着 None 走，不用手算左移。
  标签可以**拖拽重排**：`on_drag` 带一个 `TabDrag { from, name }`（拖动时跟手的是 `TabGhost` 预览），落到别的标签上 `on_drop` 调 `move_tab(from, to)`——`Vec::remove` + `insert`，同样用 None 的位置重算活动索引，所以拖的正好是活动格也不会串。
  `Ctrl+O` / 最近打开 / 拖拽在「当前已经有路径」时一律开成新标签（Typora 也是这样），只有面对未命名的空白文档才就地替换。关窗确认改成按 `any_dirty()` 判——任何一个标签脏都要弹层，「保存并关闭」会把所有有路径的脏标签一起写回；有标签从没存过就没法写，状态栏点名让你先切过去另存为。
- **能当默认编辑器用（P6 第一批）**：三件事一起做，缺一件「双击 .md」这条路就走不通。
  - `--register` 把 `.md` 关联到本程序，只写 `HKCU\Software\Classes`（当前用户级，不需要管理员——要求提权是这类小工具最容易被劝退的第一步）。用独立 ProgID `MarkDocs.md` 承载图标和 `open` 命令，而不是直接改 `.md` 的 `shell\open\command`；注册前把原来的 `.md` 指向备份到 `%APPDATA%\MarkDocs\assoc-backup.txt`，`--unregister` 照着还原。两个坑：`reg query` 对「键在但没设值」会吐 `(value not set)`，当成真值写回去会把关联指到一个不存在的地方；重复 `--register` 时读到的「原值」正是自己上一次写的 `MarkDocs.md`，得当成空处理，否则卸载后 `.md` 指向已删除的 ProgID。
  - **单实例**：本进程在 `127.0.0.1:47823` 监听，第二个实例把文件路径通过回环 TCP 递过去就退出。用 TCP 而不是命名管道，是因为 `std` 没有 `CreateNamedPipeW`，为传一行路径去拉 `windows-sys` 不值。收到的路径先落全局队列，`render` 每帧取走并用 `defer_in` 打开（只有 `render` 同时拿得到 `Window` 和 `Context`，`open_path` 才建得出编辑器）；另有一个 200 ms 的轻轮询在队列非空时 `cx.notify()` **叫醒窗口**——窗口最小化或屏幕锁着时 GPUI 不重绘，只靠 render 消费会让「双击第二个文件」看起来像没反应（这一条就是锁屏时测出来的）。
  - **会话恢复**：`%APPDATA%\MarkDocs\session.txt` 记 `active=N` 加一行一个路径，标签增删、切换、打开文件、启动时各写一次。没有路径的标签不记——恢复出一张空的「未命名」没有意义。恢复时先开第一个（替换掉刚建的空白文档）、其余开成标签、最后按 `active` 切回上次那一格。

- **关窗未保存确认**：`window.on_window_should_close` 返回 `false` 就能拦住关闭，然后由视图层自己画确认层（`pending_close`）——不用系统 `MessageBox`，因为弹层在自绘坐标系里，截图和自动化都验得到，也不会让平台线程阻塞在我们的回调里。三个出口：保存并关闭（写盘成功才关）、不保存、取消。
  遮罩色（`th().mask`）必须用 `rgba()` 而不是 `rgb()` 画：`rgb()` 丢掉 alpha 位、按不透明色处理，`0x00000033` 会变成一堵 `#000033` 的深蓝色墙，两个弹层都中过这个招。
- **标题**：整块按粗体排（`build_runs` 的 `heading` 参数），字号按级别缩放；标题折行不做悬挂缩进——缩进只对正文段落生效，标题续行和首行左对齐，和 Typora 的观感一致。
- **图片按屏幕缩放因子折算尺寸**：窗口 scale=2.0 时，一张 420px 宽的图按 210 逻辑像素摆放，正好一像素对应一个设备像素，不再被放大到 840 设备像素糊成一片。折算发生在 `image_size()`，核心库仍然只认"逻辑像素"这一个数字，换 100% 屏或改缩放比例都不用动排版代码。
- **上下方向键按列穿行**：`Editor.goal_x` 记住首次按上下键时的行内 x，之后逐行用 `ParaLayout::byte_at_x` 找回同一列，跨块时也按列还原到上一块的最后一行；横向移动、输入、撤销这些操作会清掉 `goal_x`，所以只有连续上下才会"沿一条竖线走"。
- 断行规则：中文可以在任意字间断，只有切在拉丁单词中间时才回退到上一个空格。空块只占一个空行，读进来再写出去不会把空行翻倍。
- **快速打开（`Ctrl+P`）**：核心索引在 `crates/core/src/index.rs`（倒排 + 打分 + 片段），面板状态与扫描在 `crates/app/src/palette.rs`，绘制在 `render.rs`（要复用点击回调）。
  - 索引范围：从文档往上找最近的 `project.md` 作为项目根（没有就用文档所在目录），递归收 `.md` / `.markdown`；跳过 `.` 开头的目录、`target`、`node_modules`；预算 3000 个文件 / 20000 个目录项 / 深度 8。
  - 换项目根才重建，同一目录内开新文件不动索引；空查询按路径自然序列出前 9 个。
  - 打分：标题命中 40、文件名 20、小标题 15、正文 5、frontmatter 字段 3；正文命中给一行片段。
  - **实测（`cargo run --example indexbench`，1000 篇 / 每篇 ~2000 字 / 合计 4.9 MB）**：读盘 39.8 ms、解析 54.3 ms、建倒排 176.9 ms、合计 271 ms，单次查询 3.3 ms。启动时不扫盘，所以不影响冷启动；第一次按 `Ctrl+P` 建一次。
  - **索引会落盘**：`%APPDATA%\MarkDocs\index\<项目根哈希>.txt`（`keymap.txt` 旁边那套口径）。下次打开同一个项目按 `mtime` + `size` 判断哪些文件没变，没变的直接复用上次的解析结果，只有改过的才重新读盘解析；删掉的文件条目跟着消失。缓存版本号不符或某行坏掉都当真——整份重扫或丢掉那一行，缓存删掉不影响任何功能。写盘走后台线程 + 300ms 节流，内容没变就不写。
- **图片按项目根兜底**：源文件只写 `![](logo.png)` 而图在 `assets/` 里时，先在文档目录找，找不到再用项目根递归找同名文件（`core::project::resolve_image`）。
- **替换（`Ctrl+H`）**：替换面板是查找面板的超集，共用一套命中列表（`Editor::find_all`，大小写不敏感）。
  - 单处替换走 `Editor::replace_range(block, start, end, with)`：只动这一块，文本、`runs` 样式片段、图片/公式/链接的字节位置一起维护，压一条文本撤销。
  - 全部替换走 `Editor::replace_all`：自后向前改（同一块多个命中不会让前面的偏移失效），**整篇只压一条 Structure 撤销**，`Ctrl+Z` 一次退回。
  - 替换串可以为空（等于删除命中）。
- **查找**：`Ctrl+F` 打开后，所有文本输入都改喂查询串（`EntityInputHandler::replace_text_in_range` 里先判 `search_open`），不碰文档，所以搜索框不需要第二个焦点，也不会把输入法状态搅乱。命中区间由核心 `Editor::find_all` 给出（大小写不敏感，按块跳过图片与分隔线），绘制复用选区的 quad 循环：淡黄是全部命中，橙色是当前命中，状态栏报 `命中 3/12`，`Enter` 跳下一个、`Esc` 关闭。
  多字节文本要小心：定位时若只按字节往后挪，第二次命中会切在汉字中间直接 panic（`find_all_handles_multibyte_repeats` 就是为此加的回归测试）。
- **中文输入法（组合态）**：拼音还在候选窗里的时候，它**不在文档里**——`Editor.composition: Option<String>` 单独存着，只有上屏（`commit_composition` / `replace_text_in_range`）才把字插进文本。所以拼音不参与语法解析（不会被认成 `**`、`#` 的一部分）、不进撤销栈、不会被 `markdown()` 写进文件。
  显示上它是一条**真的排版片段**：`BlockRef.ime` 记「插在哪个字节」，`build_display` 把它拼进显示串并标成 `Seg.ime`，排版按它的宽度算，于是后面的文字会被推开——早期版本只在光标处叠加画、不占宽度，拼音直接压在后文上（`demo-ime.md` 那张截图就是这个场景）。
  文字用正文色 + 强调色下划线（系统输入法约定的「未上屏」），光标贴在串尾。幽灵标记照旧占位：`caret_ghost()` 不看组合态（旧的 `active_ghost()` 会关掉），否则上屏那一刻 `**` 重新出现、整行横向跳一下。
  `Esc` 在组合中只取消这串拼音（`escape()` 最前面先判），不会顺手把查找面板也关了；候选窗定位走 `bounds_for_range`，返回光标左沿一条 2px 竖线而不是整行盒子，否则候选窗会按行盒居中飘到一边。

- **列表语义**：回车在列表里延续当前级别（`Ordered(n)` 自动变 `n+1`），空条目再回车降级成普通段落（退出列表）；标题回车后新块是段落；代码块里回车只插一个换行、不再把围栏拆成两半。
- **嵌套列表**：行首每 2 个空格算一级（一个 `Tab` 算 2 个空格，最多 6 级），层数存在 `Block::indent` 上，排版时整块右移 `18px × 层数`、可排宽度同步收窄，列表符号、任务勾选框、列表续段跟着一起移动。
  缩进是**排版属性而不是文本**：Markdown 文本里的行首空格留在 `source` 里，写回也没被动过，只有「编辑过、`source` 已丢」的块才按 `indent` 重新长空格。
  `Tab` / `Shift+Tab` 在列表项上改的是层级而不是插 4 个空格（插进去的空格在界面上根本看不见，按了像没反应），走 `Undo::Structure` 所以能逐步撤回；正文段落没缩进时 `Tab` 仍然是插空格。
  回车新建的条目继承父项层级，空条目回车退出列表时层级一并归零——否则退出后会留下一个缩进的普通段落，看着像没退。
- **引用嵌套 `> > x`**：引用没有单独的层级字段，复用 `Block::indent` 表示「去掉最外层还剩几层」，于是排版右移、`markers` 平移、`Tab` 改层级、写回 `> ` 全部白拿。
  解析时把所有连续的 `> ` 一次剥干净（正文里不留 `>`），`quote_depth()` 数出层数，`serialize_block` 按 `indent + 1` 重新长 `> `；视图层按 `indent + 1` 画竖线，左缘对齐、每层往右长一条，右端正好停在正文起点左侧。
- **缩进与智能 Home/End**：`Tab` 在光标处插 4 个空格、`Shift+Tab` 吃掉块首最多 4 个空格，两者都走文本编辑路径（撤销、序列化天然一致）；`Home`/`End` 先到当前折行的两端，再按一次才到段首/段尾。
- **撤销按"一次连续输入"合并**：`last_edit` 记住上一次落点与时间，同块、位置相接、间隔小于 600ms 的连续输入共用一份 `before` 快照，所以连打一个词、连按一串退格都只算一步；插入按落点、退格按起点对齐（退格后光标停在起点，用终点会对不上）。
- **大纲侧栏**：`Ctrl+Shift+O` 打开左侧 220px 抽屉，列出所有标题（级别越深字号越小、缩进越大），点一行就把光标放到那块、并把块顶滚到视口顶。
  只在视图层实现，core 一行没改：侧栏开着时正文可用宽度减 220、`plan_content_left` 重新居中，排版缓存按新宽度自动失效（`set_max_width` 本来就会清缓存）。
  点击命中不存状态：行高固定 26px、顶部留白 28px，用「相对窗口 y 落在第几行」直接算（`outline_row_index`，有单测钉边界），和绘制用同一组常量，两边不会漂。
  **高亮跟着正文滚**：当前小节不再看光标，而是取「视野顶部所在的块」(`layout.block_at(scroll)`)，再往前找块号不超过它的最后一个标题（`outline_active`）——所以拖动滚动条、翻页、`MARKDOCS_GOTO` 跳转之后高亮都在正确的那一节上。
  标题多到装不下时列表自己滚：`outline_follow` 把高亮行夹进 `[scroll, scroll+visible-1]`，偏移存 `outline_scroll_rows`，绘制按它平移、点击命中把偏移加回 y（两处同一个数，不会点错行）。
  `Ctrl+Shift+L` 进入过滤输入态（字符与退格都写进 `outline_filter`，不碰文档，`Esc` 退出），只留标题里含关键词的行（大小写不敏感）；侧栏顶部出现「过滤 …」提示条，输入态末尾带一个竖线光标。过滤/滚动逻辑都抽成了纯函数，`outline_filter_follow_and_scroll` 一项单测盖住四个边界。
- **表格（可编辑）**：`| a | b |` 后面紧跟 `| --- | :--: |` 才认定为表格（`looks_like_table` 要看下一行，所以解析循环从 `for` 改成了 `peekable`）。整张表是**一个块**，但它的 `text` 里存的是 **TSV**（`\t` 分格、`\n` 分行），网格只是这份文本的一种「视图」。
  这个选择是整件事的关键：光标、选区、撤销、UTF-16 偏移、行内样式全部复用正文那一套，**不需要第二套坐标系统**。反过来把网格当权威数据，就得再造一套「单元格 → 字节」的映射、一套选区模型、一套撤销记录。
  编辑语义因此全是自然结果：打字就是改文本；`Tab` 在表里是插 `\t`（跳到下一格）；`Enter` 是插 `\n`（新增一行）且不拆块；块首退格不合并——把 TSV 并进上一段会当场把表拆散。
  光标落到二维位置靠一条一次性反查：`TableLayout::cell_at` 把 TSV 字节扫成 `(行, 列, 格内偏移)`，`caret_in_cell` 只量格内前缀宽度；点击反向走 `byte_at(row, x)`——先按 y 定行、再按 x 定列、格内逐字累加宽度。命中时所有文本按左对齐算（对齐只影响绘制），否则点在居中/右对齐的格里光标会左右跳。
  排版仍是先量后定：`layout_table` 先按列量最宽单元格（`Metrics.char_width` 累加），再定列宽、列左沿；超出版心按「水位法」压缩——反复把最宽的列压到次宽列的水平，窄列保持一行放得下，不会像等比缩放那样把三字列也挤成两行。
  列宽定了之后单元格内逐字折行（`wrap_cell`），行高 = 该行最高的那一格，于是长单元格把整行撑开而不是被截断加 `…`。
  单元格里现在也跑行内解析：`**粗体**`、`*斜体*`、`` `代码` ``、`~~删除线~~` 都能出样式（`parse_cell` 把源 TSV 剥成「纯文本 + 样式段」）。难点是**两套坐标**——渲染要纯文本，光标/命中/撤销又在源字节上，所以另算一张 `src_of`（纯文本字节 → 源字节）映射，编辑仍然只改 TSV。
  未编辑的表**一字节不差**写回（`source` 还在就原样吐）；改过之后 `serialize_block` 按 TSV + 对齐表重建 `| a | b |`。
- **任务列表 `- [ ]` / `- [x]`**：解析成 `BlockKind::Task(bool)`，`text` 里只有正文、没有勾选框——所以偏移量、行内样式、光标、选区全都不用动，这是选 `bool` 而不是往文本里塞 `☐` 的理由。
  勾选框是绘图层画的 13px 圆角方框（未勾选白底灰边、勾选蓝底白勾），它不参与排版，但需要能被点中：每帧 prepaint 把方框的**窗口坐标矩形**记进 `task_boxes`，鼠标按下时先按坐标比一遍（`task_box_at`），命中就翻转状态并 `return`——点方框不挪光标，这是和点正文最重要的区别。
  翻转只改 `kind` 的一位，撤销走现成的 `Undo::Structure`（它本来就是「整块替换」语义，正好装得下类型变化），所以 `Ctrl+Z` 能退回去。已完成的行整行灰掉（`0x9aa0a6`），靠颜色和方框一起表达「做完了」。
- **脚注 `[^1]`**：正文里 `[^1]` 直接换成 Unicode 上标字符（`¹`、`¹²`）写进 `text`，标签记在旁表 `Block.footnotes: Vec<(起, 止, 标签)>` 里。用上标码点而不是「小字号 + 抬 baseline」，是因为前者不用改变行高、不用第二套排版参数，光标和折行照旧。
  序列化时按区间把上标还原成 `[^1]`，所以没编辑过的段落仍然写回原文；改过正文的脚注定义用块里记着的标签重新长成 `[^标签]: 正文`。
  定义行 `[^1]: 说明` 是 `BlockKind::FootnoteDef` 块：正文存在 `text` 里（可编辑），`source` 存原始行（写回时原样吐）。它在界面上**是可见的**——和链接定义行不同，文末不留一块灰色空白更符合阅读习惯；每行开头由一个常驻 ghost 标出灰色上标标签（`¹  `），看起来就是 Typora 文末的脚注区。
  上标和链接共用同一套染色与命中：`Ctrl+点击` 上标 → 光标跳到对应定义块并把块顶滚到视口顶（不开浏览器，走 `jump_to_footnote`）。
- **缩进代码块**：四空格开头的连续行合成一个 `CodeFence(None)` 块——正文剥掉 4 空格、`source` 留原始行，所以渲染是代码块、写回还是缩进写法，一个字节不变。只在「前一块是空行/文档开头」时成立，且首行长得像列表项（`- `、`1. `、`> `）时不当代码块，否则会把列表的嵌套续行吃掉。
  顺带修掉一个老 bug：围栏代码块的 `source` 里少了收尾的三个反引号，存一次文件就等于把代码块「打开」，后面的内容会被当成代码——现在解析时就补记上，`fenced_code_block_keeps_its_closing_fence_on_write_back` 盯着。
- **行间公式 `$$…$$`**：不引 LaTeX、不引 MathJax、不引 SVG，自己在 `crates/core/src/math.rs` 里做——先是手写解析器把源码变成 `MExpr` 语法树（`Row` / `Sym` / `Frac` / `Sqrt` / `Script` / `Big` / `Text` / `Space`），再做 TeX 那套盒子模型（`MBox { w, asc, desc, items }`，`cat` 拼接、`shift` 平移），最后输出一串绘制项：
  - 字形项 `MItem.glyph: Some(Glyph { text, size, italic })`，带自己的 x、y、字号；
  - 规则线 `glyph: None`（分数线、根号横线），就是一个待填的矩形。

  视图层只做搬运：字形 `shape_line` 后画到 `base_y + y`，规则线直接铺 `quad`。**基线对齐靠的是 `MItem.asc`**——核心算的 ascent 是「视觉墨迹」的估计，字体真实的 ascent 往往不同，所以绘制原点要按 `上沿 + (核心 asc − 字体 asc)` 修正，否则根号和求和号会整体偏上。
  支持的子集：`\frac`、`\sqrt[n]{}`、`\sum`/`\prod`/`\int`/`\oint`/`\lim` 的上下限（大运算符按 1.35 倍画、上下限居中摆正上下方）、上下标（0.66 倍）、希腊字母与常用关系符/运算符、`\sin` 等函数名正体、`\text{}`、`\,` `\;` `\!` `\quad` `\qquad` 间距、`\left`/`\right`。关系符与二元运算符两侧自动留气口。
  认不出的命令**按字面画出来**，不吞字——写错一个 `\foo` 你会在屏幕上看见 `\foo`，而不是一片空白。
  光标进公式块就退回显示 LaTeX 源码（和其他块「光标处语法显形」一致），移开又变回公式；模型里 `text` 只存剥掉 `$$` 的源码，没编辑过的块写回一字节不差。
- **行内公式 `$…$`**：和行内图片同一套做法——`text` 里落一个 `U+FFFC`，源码进旁表 `Block.inline_math`，所以偏移量、光标、选区、撤销都不需要第二套坐标；序列化时把对象字符还原成 `$源码$`。
  排版时 `math::parse` + `math::layout` 拿到宽高，当作一个「不可拆的对象」参与行宽累计：放得下就跟文字同 baseline 挤在一行，放不下先断行；行高按公式的 asc+desc 涨（上限 2.4 倍行高，避免一个 `\frac` 把整段撑开）。
  识别规则刻意保守：`$$` 拒（那是块级）、`$ ` 开头拒、`x$ ` 结尾拒、跨行拒、空内容拒、`\` 转义跳过——所以「花了 $5 元」「$x` 这种误判不会发生（单测 `inline_math_rejects_lookalikes`）；带态维护另有一份 `inline_math_roundtrips_and_follows_edits` 管「打一个字公式右移、删掉区间就丢弃」。导出 HTML 时不渲染成图，原样吐回 `$…$` 交给页面自己挂 MathJax。
- **Mermaid 流程图**：` ```mermaid ` 代码块不再是代码——有把握解析就画成图，解析不了（`sequenceDiagram`、写坏了）就照原样当代码块显示，**绝不吞内容**。
  同样不跑外部进程：`crates/core/src/mermaid.rs` 自己解析 + 自己布局。解析器认得 `graph/flowchart TD|TB|BT|LR|RL`、四种节点形状（`[]` 矩形、`()` 圆角、`{}` 菱形、`(())` 圆，外加 `>]` 尖角）、六种边（`-->` / `---` / `-.->` / `-.-` / `==>` / `===`）、边标签（`-->|文字|` 与 `A -- 文字 --> B`）、`<br/>` 换行；`subgraph` / `classDef` / `style` / `click` 这些装饰语句直接跳过。
  布局是「最长路径分层 + 层内居中」：每条边的目标层 = 源层 + 1（取最大，环形图靠迭代上限收敛），层沿主轴累加、层内沿副轴排开；`BT` / `RL` 靠**层序反转**实现，不镜像坐标（镜像会把字也翻过去）。边走正交折线：出口 → 半空 → 入口，**中间层挡着别的节点时自动绕到那一摞的上边或下边**（否则线会穿框、标签会压在别人的字上），标签贴在「离目标最近的那段长线」中间。
  视图层只搬东西：闭合形/折线交给 `PathBuilder`（`stroke` 描边、箭头三角 `fill`），文字按基线 `shape_line`。踩到的坑：`window.paint_path` 只能在 paint 阶段调用（在 prepaint 里调会 panic「this method can only be called during paint」），所以 `Path` 先在 prepaint 里 build 好、存进 `PrepaintState.paths`，paint 时按「底色 → 线 → 文字」的顺序刷。
  画成图的块**不再画代码块头部条**（那条「mermaid · 6 行」压在图上，看着像渲染失败），光标进去退回源码时才出现，和普通代码块一样能换语言、能折叠。

- **打开 Word / PDF / HTML**：`Ctrl+O` 或拖进来都能打开 `.docx` / `.pdf` / `.html`，转成 Markdown 进编辑器，**按 Ctrl+S 落成同目录同名的 `.md`**（`D:\doc\报告.docx` → `D:\doc\报告.md`）。转换全在 `crates/core/src/import.rs`，只依赖 `zip`（解 docx）和 `pdf-extract`（抽 PDF 文本层）。
  - **docx**：自己扫 `word/document.xml`——`w:pStyle` 认 `Heading1..6`/`Title`（中文样式名「标题 1」也认），`w:b`/`w:i`/`w:strike` 按 run 开关成 `**`/`*`/`~~`，`w:numPr` + `numbering.xml` 的 `numFmt` 区分项目符号和有序编号（`bullet` 才画 `- `，`decimal` 这类按层计数成 `1. `，回到上层时下层清零），`w:tbl` 出 GFM 表格，`w:drawing` 里的 `a:blip` 顺着 `document.xml.rels` 找到 `word/media/`，把图片写到 `<名字>.assets/` 再在正文里写相对路径。
    run 级样式的坑：`<w:b/>` 是自闭合的，没有结束标签，所以不能「遇到 b 就开、遇到 /b 就关」——要按 run 记状态，`</w:r>` 时复位；写标记也要按「当前段落已经开着哪些」同步（`sync_marks`），否则连续两个粗体 run 会写成 `**a****b**`。
  - **pdf**：只拿文本层，没有字号/颜色，按形态猜结构——空行分段、行首 `•`/`·`/`▪` 换成 `- `、`1.`/`1）` 规整成 `1. `、短且无句末标点还不含逗号的当二级标题（PDF 里字号信息拿不到，所以一律 `##`）。中文之间不插空格，英文/数字之间插。
  - **html**：自己切标签，认标题、段落、`strong`/`b`、`em`/`i`、`del`、`code`、`pre`（`class="language-xx"` 取语言）、`ul`/`ol`/`li`（含嵌套缩进）、`table`、`blockquote`、`a`、`img`、`hr`，实体（`&amp;` `&nbsp;` `&#xNNNN;`）都还原；`head`/`script`/`style` 整段丢掉。
  打开这类文件后**在硬盘上还不存在 .md**，所以先按「有未保存改动」处理（标签上带 ●，关窗会提醒），状态栏写明「按 Ctrl+S 保存为 xxx.md」；最近打开列表记的是**来源文件**，点它等于再导入一次。
  启动路径也走同一套逻辑（`load_source`）：以前这里直接 `read_to_string`，读二进制读不出就退回示例文档，一旦按了 Ctrl+S 会把示例文档写回原文件——踩过这个坑之后 `load_source` 成了唯一入口。

## 已知缺口

- 功能现状与待开发项见 `docs/FEATURE_SCOPE.md`，基础架构与 kit 迁移阶段见 `docs/ARCHITECTURE.md`。
- 关窗确认层的「保存并关闭」在文档还没有路径时不会直接关，而是转去另存为——存完要再关一次。做成一键「另存为 → 关窗」需要一个临时状态位，暂时按前者处理。
- `Ctrl+O` 遇到脏文档只提示、不弹三选一确认层，需要先保存或先关窗放弃。
- 查找有「下一个」和替换（`Ctrl+H` 当前文档 / `Ctrl+Shift+H` 整个项目，`Ctrl+Enter` 执行），但没有反向查找、没有全词匹配；项目替换按行匹配（跨行的查询串匹配不到），预览只显示命中行本身；关闭面板不会清空上次的查询串，但命中高亮只在面板打开时显示。
- 大纲支持跟随滚动与关键词过滤了（`Ctrl+Shift+L`），但还不支持折叠/展开子级，也没有「只看 h1/h2」的级别开关；过滤是子串匹配，不是正则或模糊匹配；只有一级到三级的字号区分，更深的小节按三级算。
- 标签上有关闭按钮、也能拖拽重排、能中键关闭了，但不能拆分窗口；拖拽没有插入位置的指示线（松手才知道落到哪），也不能拖出窗口变成新窗口。导出已有 HTML / Word(.docx) / EPUB / 静态站 / PDF（先排版成 A4 打印版 HTML，再交给系统里的 Edge / Chrome 无头 `--print-to-pdf` 出真 `.pdf`，不自研 PDF 引擎；机器上没有 Edge / Chrome 时会退回存打印页 HTML 并提示）、以及按项目（`.git` 项目根或 `project.md`）整书导出；但**没有** PDF 页眉页脚/页码配置、封面与目录样式不可配、EPUB 没过 epubcheck 之类的外部校验、静态站不带站内搜索索引。单篇导 HTML 时图片路径按原样写出去，文档与图片要放在一起才看得到图（整书导出才会把图片打进产物）。
- 表格：跨单元格选区只能整块选（选区高亮按单块区间画，跨行的部分会连成一整条），格内链接不认点击。
- 只支持 `**` `*` `` ` `` `~~` 四种行内样式；链接支持行内式、引用式与裸地址（`http(s)://`、`www.`、`mailto:`），行内公式支持 `$…$`，但**不保留** `[文字](url "标题")` 里的标题——地址是对的，标题只是不进模型；`$…$` 里的公式同样只认行间公式那套 LaTeX 子集。
- 引用嵌套只到排版层：`> > x` 画两条竖线、正文右移，但「引用里再嵌列表」仍是平铺（列表块不会因为前面有 `>` 就多缩一层）。
- 任务列表的点击只在本机验证到「几何命中 + 状态翻转 + 渲染」这三段：合成鼠标事件在这台机器上打不到 GPUI 窗口（`SetCursorPos` 与 `GetWindowRect` 的坐标虚拟化不一致），所以鼠标那段靠 `MARKDOCS_TOGGLE` 钩子截图、命中逻辑靠 `task_box_at` 单测覆盖。
- 图片只支持本地文件（相对路径按文档所在目录解析），网络图、GIF 动画、SVG 都不处理；不能拖拽缩放，alt 不会保存（编辑后再序列化会变成 `![](url)`）。行内图片的行高规则是固定阈值（1.6 倍行高），不做 baseline 的精确对齐——图片底边贴行底，而不是严格的字母基线。
- 大文档打开时只排首屏，剩下的按帧补齐——这几帧里总高度还只统计到已排过的块，所以滚动条会从短到长「长」一下，`Ctrl+End` 之类「直接到末尾」的操作也要等几十毫秒才准确（滚到底会自动追排，不会卡住）。
- 输入法组合串只加宽度、不参与折行：拼音长到超过版心时会向右溢出（正常拼音很短，没为此再拆一层断行逻辑）；候选窗位置用的是上一帧 `prepaint` 记下的光标矩形，所以窗口刚滚动完、还没重绘的那一瞬间会偏一帧。
- 导入只做「结构保真」：docx 不读 `w:styles.xml` 的样式继承（默认字体/字号）、不转页眉页脚/批注/文本框/OMML 公式/脚注，中文编号（`一、`/`（1）`）一律写成 `1. 2.`，表格单元格里不做行内样式；PDF 只有文本层，标题一律 `##`、表格拍平成一行行文字、粗斜体丢失；HTML 不跑 CSS（`display:none` 的内容也会被转出来，`<span style>` 里的粗斜体认不出来）。
- 代码块着色是词法级：多行字符串、宏、泛型嵌套这类上下文相关的东西不保证正确。
- 公式只认上面列的 LaTeX 子集：`\begin{aligned}` 之类的环境、`\hat{}`/`\bar{}`/`\vec{}` 重音都不支持，`\left(`/`\right)` 也不会自动长高（只当普通括号）；导出 HTML 时公式写成 `<div class="math">\[…\]</div>`，需要在页面里自己挂 MathJax/KaTeX 才会渲染。
- 解析缓存只在**当前进程内**有效（不做磁盘序列化）：重启后第一次打开同一份文件仍然是完整解析。块树字段多，落盘格式的维护成本比它省下的时间贵，而且那时系统文件缓存已经热了。
- 图片逐帧解码没有做后台线程：解码仍在本帧的 `prepaint` 里完成，只是每帧限量一张。所以「一屏 30 张大图」全部出齐要 30 帧（约半秒），期间位置留着占位框而不是空白跳版。
- Mermaid 只做 flowchart：`sequenceDiagram` / `classDiagram` / `gantt` / `pie` / `stateDiagram` 都不认（会退回显示源码），`subgraph` 分组、`classDef` 配色、点击跳转也不支持；图宽超过版心不缩放（会溢出），不导出到 HTML（导出时仍按代码块写 `<pre>`）。
- `Ctrl+S` 的物理按键路径没在本机做过自动化验证（Windows 前台锁定，脚本抢不到焦点），但按键映射与"序列化 → 写盘"这条链路已由 `examples/roundtrip` 覆盖。
- 中文排版微调只压**收尾类**标点（`，。、；：！？）》」`）：开引号/开括号要压左侧，那需要移动字形本身而不是改推进宽度，暂不做；标点挤压在行末也照压（行末半格空白没人看得见，所以没做特例）。
- 文件关联的最后一公里在系统那边：`.md` 若已有 `UserChoice`（本机是 Typora），`--register` 只能把我们写进「打开方式」列表并给出提示，真要顶掉得用户自己 `--take-over` 或在设置里改——那个键带系统哈希，第三方写会被判篡改。

## 工具链与 GPUI

工具链钉在 `rust-toolchain.toml` 的 Rust 1.100.1，`gpui` / `gpui-macros` / `gpui_platform` 直接用 crates.io 上的 0.3.0 原版。
组件与窗口宿主用 `gpui-kit 1.0.0`（features：`assets` / `component` / `gpui-pre` / `x11`），和 DbGlass 同一套底座；
窗口根是 `gpui_kit::component::Root`，Dialog / Tooltip / 通知层都挂在它上面。细节见 `docs/ARCHITECTURE.md`。
（Fast Compare、DbGlass 也已统一到 gpui 0.3.0 + Rust 1.100.1。）

## 路线图

还没做的事见 [ROADMAP.md](ROADMAP.md)：先把设置窗表单、对话框体系、外围组件迁到 gpui-kit，
再补 IME 收尾、窗口几何持久化、Mermaid 新图种与导出增强。功能现状（已有 / 待开发）以
[docs/FEATURE_SCOPE.md](docs/FEATURE_SCOPE.md) 为准。
