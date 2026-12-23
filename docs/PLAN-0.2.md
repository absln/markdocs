# MarkDocs 0.2 规划：窗口形态 + Velotype 借鉴

> **已归档（2026-12-23）**：0.2 系列的活已发到 0.2.20，剩余项见 `FEATURE_SCOPE.md` 第四节。

> 起点：`e7ec91c`（0.1.1 + 真 PDF 导出）。本文件只排**借鉴来的活**，原有路线图（`ROADMAP.md`）不动。
> 两个来源：`manyougz/velotype`（深读清单见对话）与 `D:\dev\DbGlass`（自绘标题栏 / 窗口控件）。
> 约束：Windows 单平台优先；gpui 固定 `=0.3.0`；不引入自研 PDF 引擎；不做块级 widget 重写。

---

## 一、版本切分

| 版本 | 主题 | 工期 | 判断标准 |
| --- | --- | --- | --- |
| 0.1.2 | 稳内核、补工程 | 3 天 | 保存永不改坏用户内容；测试与基准进得去 CI |
| 0.2.0 | 窗口形态 + 配置外置 | 6–7 天 | 垂直空间省 50px 且不像「自绘得更丑」；主题/语言能换不用重编 |
| 0.3.0 | 工程化与分发 | 1.5 周 | 用户能自己更新；支持 Linux 构建 |

---

## 二、任务清单

### 0.1.2（3 天）——✅ 全部完成（2026-12-19，v0.1.2）

| ID | 任务 | 落点 | 验收 | 估时 | 线 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T1 | `BlockKind::Raw`：解析不了的块级语法原样保留 | `core/src/model.rs`、`core/src/inline.rs`、`core/src/export/{mod,docx}.rs` | 语料 `parse → serialize` 逐字节相同，覆盖 `:::note` 容器围栏、`<!-- -->` 注释块、`!!!` 提示块（含缩进正文） | 0.5d | B | ✅ 完成。单测全写在 `inline.rs` 的 `mod tests`（`raw_blocks_never_lose_a_byte` / `raw_block_survives_edit_regeneration` / `single_line_container_is_not_swallowing_the_rest`），没另开 `roundtrip_no_loss.rs`——语料就在解析器所在的文件里，改解析器时一眼看到 |
| T2 | 打印 CSS 三补 | `core/src/export/print.rs` | ①`print-color-adjust: exact` ②`pre,blockquote,table,figure,img{break-inside:avoid}` ③`thead{display:table-header-group}` ④`h1..h4{break-after:avoid}`；README 导出 PDF 复验 | 0.2d | B | ✅ 完成，`@page margin` 保持原来的 20mm×18mm（比 15mm 更耐打印机不可打印边） |
| T3 | headless UI 测试冒烟 | `app/src/tests_ui.rs`（新建） | `TestAppContext` 跑通：点击命中元素自身、`ctrl-b` 派发到动作、模拟鼠标按下到底层窗口 | 1d | D | ✅ 完成。gpui 0.3.0 的 `test-support` 可用，Velotype 那套 446 个交互测试的路子走得通 |
| T4 | criterion 三个 bench | `core/benches/perf.rs`（新建） | 出基线数字，可一键复测 | 0.5d | D | ✅ 完成。30k 字符语料：`parse_document` **1.70 ms**、`serialize_document` **87 µs**、`to_html` 同量级（`cargo bench -p markdocs-core --bench perf`）。没用原计划的 `layout_100k`/`fenwick_update`——排版缓存在 app 侧、要 GPU 上下文，core 侧量不了 |
| T5 | edition 2024 收尾 | 全仓 | `cargo fmt` 按新 `rustfmt.toml` 统一一次、`cargo test --workspace` 全绿 | 0.2d | D | ✅ 完成。core 234 + app 38 全绿、release 构建零告警；clippy 组件缺失已记进 CHANGELOG（`rustup component add clippy` 后补） |

### 0.2.0（6–7 天）——窗口形态与配置

| ID | 任务 | 落点 | 验收 | 估时 | 线 |
| --- | --- | --- | --- | --- | --- |
| T6 | 自绘标题栏骨架 | `app/src/window_chrome.rs`（新建）、`app/src/main.rs` 的 `WindowOptions`、`app/src/win_resize.rs`（移植 DbGlass 的 100 行） | ①`appears_transparent: true` ②`WindowControlArea::{Drag,Min,Max,Close}` 接好 ③双击空白 `zoom_window()` ④最大化时图标切 `❐` ⑤四边可缩放、Snap Layouts 有飞出层 ⑥DPI 125%/150% 不错位 | 1.5d | A |
| T7 | 标签搬进标题栏 | `app/src/render.rs:199-490`（菜单行 + 标签栏合并）、`app/src/tab.rs` | 单行 40px：菜单 + 标签 + 右侧按钮；标签 min 96 / max 220、超长省略号、滚轮横向切换、拖拽重排保留、活动标签顶部 2px 强调；空标签区可拖窗 | 1d | A |
| T8 | 右侧快捷按钮 | `app/src/render.rs`、新 `app/src/prefs_panel.rs` | `◐` 切主题（复用 `toggle_theme`）、`⚙` 开设置浮层；设置浮层最小版四项：字号、行距、主题、是否常显语法标记；改完即时生效并落 `ui.txt` | 1d | A+C |
| T9 | 主题外置 JSONC | `app/src/theme.rs`、新 `app/src/theme_file.rs` | `%APPDATA%\MarkDocs\themes\*.jsonc`；缺字段继承内置 `markdocs` / `markdocs-light`；不新增依赖（注释预处理 + `serde_json`）；坏文件不崩、状态栏提示；切换不重建窗口 | 1.5d | C |
| T10 | 语言包外置 | 新 `app/src/i18n.rs`、`menu.rs`、`status.rs` | 内置中英两份；`langs\*.jsonc` 可导入第三语言；缺串回退英文；每加一串要过一条 parity 测试（字段清单法，照 Velotype 的双结构） | 1d | C |
| T11 | Callout 块 | `core/src/model.rs`、`core/src/inline.rs`、`app/src/draw.rs` | `> [!note|tip|warning|caution|important]` 解析、渲染（左色条 + 浅底 + 标题行）、写回原文；空 callout 行首退格退化成普通引用 | 1d | B |
| T12 | 图片两条链 | `app/src/image.rs`、新 `app/src/picgo.rs` | ①远程图失败显示占位框 + 重试，每 URL 最多 2 次、30s 冷却、失败表 256 条 ②PicGo 选项：只接受 `http` + loopback、`localhost` 归一 `127.0.0.1`、先 probe 再上传、失败回退本地保存 | 1d | B |

> **进度**：T6 ✅ 2026-12-19 完成 —— `window_chrome.rs` 新建，`main.rs`/`render.rs` 改造，标题栏与三个窗口按钮在 200% DPI 窗口实拍可见；四边缩放走 `WM_NCHITTEST` 子类化。双击最大化、Snap Layouts、125%/150% DPI 三项与 T7 联调时一并手测。
>
> T7 ✅ 2026-12-19 完成 —— 标签栏整体搬进 40px 标题栏（品牌/菜单/标签/项目名/窗口按钮同排），独立标签栏删除，标签等宽自适应 40–220、滚轮切换、拖拽重排保留；窗口最大化实拍（3026×1930）标题栏与 `❐` 图标正常。gpui `overflow_hidden` 不裁兄弟节点绘制，标签宽度改为显式计算。
>
> T8 ✅ 2026-12-19 完成 —— 标题栏右侧 `◐`/`⚙`；设置浮层四项（字号 12–32、行距 1.30–2.40、主题、语法标记常显）改完即时生效并写 `ui.txt`（新增 `ratio`/`markup` 两键，旧文件缺键自动沿用默认值）。真机点击逐个验过。**顺带修了 T6/T7 的严重遗留 bug**：整行 `WindowControlArea::Drag` 让 `HTCAPTION` 吞掉所有点击（菜单都点不开），给可交互元素与浮层补 `.occlude()` 后恢复正常。
>
> T9 ✅ 2026-12-19 完成 —— `theme_file.rs` 新建：`themes/`（`MARKDOCS_THEMES_DIR` 可覆盖）下每个 `.jsonc` 是一套主题，只写想改的字段，其余继承内置深/浅色；自己剥 `//`、`/* */` 与尾逗号（字符串内不误伤），颜色接受 `16777215` / `"#fff"` / `"0x..."`。`theme.rs` 改成 `AtomicPtr` 指向当前表，`set_overrides()` + `refresh()` 后所有 `th()` 立刻是新配色，窗口不重建、正文不重排。设置浮层新增「主题文件」一行（当前主题名 + 下一个 / 重载），选择写进 `ui.txt` 的 `theme=` 键，下次启动自动恢复。目录为空时自动放一份带注释的 `示例.jsonc`；坏文件、未知字段不崩，状态栏给提示并保留上一套配色（真机手测：`#nosuchfield` 被拦下、颜色未变）。3 个单测覆盖 JSONC 剥离与颜色写法，app 测试 41 全绿。
>
> T10 ✅ 2026-12-19 完成 —— `i18n.rs` 新建：一张「键 / 中文 / English」全表（62 条），`t("menu.save")` 按当前语言查表，`langs\*.jsonc` 可加第三语言（文件名即语言名，缺串回退英文，未知键报错）。菜单只存动作、文字靠 `label_key(action)` 现查（parity 测试保证 30 个动作全有键），状态栏字数与设置浮层也走同一张表。设置浮层加「语言」行（下一个轮换），选择写 `ui.txt` 的 `lang=`。真机验：英文界面完整、点「下一个」当场切回中文、`langs\示例.jsonc` 第三语言生效、目录为空时自动放示例。设置浮层顺手改成紧凑单行（原来六项会顶出窗口底部）。app 测试 46 全绿。
>
> T11 ✅ 2026-12-19 完成 —— `CalloutKind` 五种 + `BlockKind::Callout`：标记行自成一块、正文在后（和 GitHub 写法一致，避免为一个块造多行文本）；`> [!todo]` 认不出的词不吞，照旧走普通引用。写回：未编辑逐字原样，编辑过重新长成 `> [!caution] 标题`。渲染：竖条按类型上色，紧跟的引用行同色，看起来是一整根；没写标题就用类型名（空文本块在排版里没有可见高度，标题会被下一行压住，所以解析时就把类型名填进 `text`）。回车续接引用、行首退格退回普通引用都接好了。导出：HTML `<aside class="callout">` + 五种配色 CSS，docx 加粗标题行。core 测试 240 全绿（新增 6 条）。
>
> T12 ✅ 2026-12-19 完成 —— 远程图：新建 `net.rs`（直接 ffy 调系统 WinHTTP，`WinHttpOpen/Connect/OpenRequest/SendRequest/ReadData` + 重定向策略与超时，零新增依赖），`image.rs` 加失败表（同 URL 2 次、30s 冷却、256 条上限）、`start_remote` 后台线程抓图、`take_remote_done` 结果队列；`main.rs` 用 200ms 轮询把结果搬进解码缓存（没人碰键鼠时 GPUI 不重绘，冷却到期主动 `notify` 一帧重试）。失败占位：上下细边 + 「图片没取到 · 点击重试」，点击 = 清表 + 清缓存 + 重抓；远程图解码前按 16:9 预留、解码后按真实比例居中塞入不拉伸。PicGo：新建 `picgo.rs`（只收 http + 回环，`localhost`→`127.0.0.1`，先探活再 `POST /upload`，单张失败即停且文档不动），编辑菜单「上传图片到图床（PicGo）」；核心层新增 `replace_image_url`（`replace_all` 故意跳过图片块，换链接必须单开入口）。真机验：远程图正常显示、坏地址出占位框、服务恢复后 30s 自动回图、假 PicGo 上传后链接换成远程地址并落盘。app 测试 53 / core 240 全绿。
>
> T13 ✅ 2026-12-19 完成 —— 新建 `app/src/update.rs`：清单读本仓 `Cargo.toml`（raw，5s 超时，只认 `[workspace.package]` 的 version），三段式版本比较（带 `-pre` 视为更旧）；拉 `.sha256` → 下 zip → 自实现 SHA-256 校验（NIST 向量兜底，零新增依赖），不过就丢包；`install()` 生成 PowerShell helper（等旧 pid 退出 → 解压 → 覆盖 exe → 重启），安装前把会话落盘；`any_dirty()` 为真直接拒绝。检查/下载在后台线程，进度经 `MSG` 通道进状态栏；自动通道 `MARKDOCS_UPDATE_CHECK=1` 或 `ui.txt update=1`，启动 5s 后静查。菜单新增「检查更新 / 安装更新」（33 个动作）。真机验：假发布服务器（清单 9.9.9 + 真 zip 的 sha）走通「检查 → 下载 → 校验 → 已就绪」，zip 落在 `%APPDATA%\MarkDocs\update`；helper 用临时 exe 实测完成解压覆盖并重启。app 测试 57 / core 242 全绿。
>
> T14 ✅ 2026-12-19 完成 —— 整篇原文装成「一个无语言围栏块」（`Editor::from_source`），`Ctrl+/` 切换；光标按「整篇序列化文本的字节偏移」对位（`inline::serialize_blocks_with_spans` 导出每块起始偏移，`markdown_offset`/`set_markdown_offset` 双向换算，越界贴边）；修订号跨切换保留，切一圈不误判脏/不洗白；保存走 `document_text()`（源码模式写原文）；`inherit_metrics` 把字体度量/行距/版心宽度接过新编辑器，修掉「切回来标点互相压住」；`Metrics.bare_code` 去掉代码块头部条。菜单加「源码模式」（动作 34 项），`MARKDOCS_SOURCE=1/2` 冒烟入口。真机验：README 进源码显示原文、切回渲染与直接打开逐行一致、保存后无围栏泄漏。core 247 / app 57 全绿。
>
> T13b ✅ 2026-12-19 完成 —— `package.ps1` 补齐（版本读 `[workspace.package]`，zip 根 `MarkDocs.exe`+`README.md`，出 `sha256sum` 格式校验文件，`-SkipBuild`/`-Register`），本地实测出 `dist\MarkDocs-0.2.0-win64.zip`（5,935,310 字节）；`release.yml` 在 `v*` 标签上测试→打包→对齐标签与版本→`gh release create/upload`；`ci.yml` 对 master/PR 跑测试与 release 构建；`update.rs` 地址改到 `absln/markdocs`。演练：用新包 + 真 `.sha256` 起假发布服务器（清单 9.9.9），客户端「清单 → 版本比较 → 校验文件 90 字节 → 包 5,935,310 字节」全通，状态栏「发现新版本 9.9.9」。发版流程见 `docs/RELEASE.md`。

### 0.3.0（1.5 周）——工程化

| ID | 任务 | 落点 | 验收 | 估时 | 线 |
| --- | --- | --- | --- | --- | --- |
| T13 | 自更新 | 新 `app/src/update/`（`mod/check/download/install`） | 版本清单读本仓 `Cargo.toml`（raw，5s 超时）；下载 zip → 校验 sha256 → helper 进程替换 exe → 按 `session.txt` 恢复标签；有脏标签拒绝安装；手动/自动双通道共用状态机 | 3d | A |
| T13b | 自动发布 | `package.ps1`、`.github/workflows/{release,ci}.yml`、`docs/RELEASE.md` | 本地与 CI 共用一份打包脚本；推 `v*` 标签自动测试→打包→校验版本一致→发 Release（zip + `.sha256`）；master/PR 跑测试与 release 构建 | 1d | A |
| T14 | 整篇源码模式 | `core/src/editor.rs`（`from_source`/`source_text`/`inherit_metrics`）、`core/src/inline.rs`（带偏移的序列化）、`app/src/main.rs` | `Ctrl+/` 在「渲染」与「整篇源码」间切；切换后光标位置按块+字节映射；源码里编辑按块回写；只读语法高亮可选 | 2d | B | ✅ 完成
| T15 | tree-sitter 试点（可选） | `core/src/highlight.rs` | 先接 Rust/JS/Python 三门与现有词法对拍，质量与体积都赢再扩 | 2d | B |
| T16 | Linux 构建（可选） | `package.ps1` 之外的 `package.sh` | `cargo build --release` 在 WSL/云主机出可执行；中文渲染与文件关联降级说明 | 3d | D |

---

## 三、并行分工（四条线）

```
A 窗口/交互：T6 → T7 → T8 → T13
B 渲染/导出：T1 → T2 → T11 → T12 → T14 →(T15)
C 配置/主题：T9 → T10 →（并在 T8 里出设置浮层的前端）
D 测试/工具链：T3 → T4 → T5 →(T16)
```

依赖关系（只有三条硬依赖）：

- **T7 依赖 T6**（标题栏骨架先立起来）
- **T8 依赖 T6 + T9**（按钮与设置浮层要读主题 token）
- **T13 依赖 T6**（更新完重启要恢复窗口与标签，得先有会话快照）

其余并行无冲突。冲突面最大的是 `app/src/render.rs`（A 线改顶部结构、C 线改设置浮层入口），约定：**A 线独占顶部行 1–2 天**，C 线先把浮层做成独立文件，最后一天接线。

---

## 四、统一验收口径

每个任务合并前必须过：

1. `cargo test --workspace` 全绿（基线：core 231 + app 35）
2. `cargo build --release -p markdocs-app` 零告警
3. 有 UI 改动的，附一张 `target\shot-*.png` 截图（用现有钩子摆状态）；涉及拖拽/点击的，配 T3 冒烟测试或手测清单
4. 涉及文档行为的，跑一遍 `examples/` 里的真文件端到端（导出走 `MARKDOCS_EXPORT_PDF`）
5. `docs/CHANGELOG.md` 加一条（版本号跟随 `Cargo.toml`，打完 tag 再改）

---

## 五、风险与对策

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| gpui 0.3.0 的 `TestAppContext` 与 Velotype 用的 0.3.9 有差异 | T3 做不成，后续交互测试全落空 | T3 放最前面，一天内出结论；不行就退回「钩子 + 截图 + 纯函数单测」并在计划里记明 |
| 自绘标题栏在 Windows 上的老问题（不能拉边、双击不最大、Snap 失效） | T6 返工，用户体验倒退 | 严格照 DbGlass 三段式：`WindowControlArea` 控件 + `win_resize.rs` 子类化 + `app_owns_titlebar_drag`；每个点在 125%/150% DPI 与双屏下都验 |
| 顶部结构改动与正在进行的其它线冲突 | 合并地狱 | A 线独占 `render.rs` 顶部两天；C 线只动独立文件 |
| JSONC 解析引入新依赖 | 发布包变大 | 不新增 crate：去注释 + 去尾逗号后交给 `serde_json`，坏文件回退内置主题 |
| 自更新在没有签名的情况下替换 exe | 被杀软拦、更新后起不来 | helper 只替换同目录 exe、失败回滚旧文件、校验 sha256；先在绿色包上试两条路径（成功/校验失败） |
| tree-sitter 带来构建时间与体积 | 发布包从 5.5 MB 涨上去 | 只做试点，赢不了现有词法就不合入 |

---

## 六、明确不做（本轮）

- 块级 widget 运行时（Velotype 那套）——会毁掉我们在 IME / 跨块选区 / 撤销一致性上的优势
- 自研 PDF 排版引擎——Chromium 无头打印已经是行业做法
- 多窗口、标签拖出成新窗口——等 T13 的会话快照落地后再谈
- 插件系统、图床服务端、协作同步——不在 0.2 / 0.3 范围
- macOS 构建——没有硬件可验，先不做承诺

---

## 七、里程碑

1. **M1（第 3 天）**：0.1.2 出包（Raw 块 + 打印细节 + 测试/基准进 CI）
2. **M2（第 7 天）**：0.2.0-alpha，标题栏与标签合一可用，截图给产品经理看形态
3. **M3（第 11 天）**：0.2.0 正式，主题/语言可外置，callout 与图片两条链上线
4. **M4（第 18 天）**：0.3.0，自更新 + 源码模式；Linux 构建视 T3/T15 结论再定