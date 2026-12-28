# MarkDocs 基础架构

基础架构与 DbGlass 同一套：官方 GPUI 0.3.0 + gpui-kit 1.0.0 做窗口与组件底座，
自研的只有文档排版与编辑内核。本文只写「现在是什么」和「接下来往哪挪」，功能范围见
[`FEATURE_SCOPE.md`](FEATURE_SCOPE.md)。

## 一、底座

| 层 | 选型 | 说明 |
| --- | --- | --- |
| 语言 / 工具链 | Rust 1.100.1 | `rust-toolchain.toml` 钉死，三仓一致 |
| 窗口与渲染 | `gpui = "=0.3.0"` + `gpui_platform = "=0.3.0"` | crates.io 官方版本，不是 fork |
| 组件与窗口宿主 | `gpui-kit = "=1.0.0"` | features：`assets` / `component` / `gpui-pre` / `x11`（去掉 `tree-sitter-sql`） |
| 图像 | `image 0.25` | 与 gpui 同一版本，`Frame` 类型才能互通 |

`gpui-kit` 的默认后端就是官方 gpui 0.3.0，因此整棵树只有一套 element 类型，不存在双版本。

## 二、启动顺序

```
application().run
  ├─ gpui_kit::init(cx)        主题 / 图标 / 默认键位 / Tooltip 计时（必须在第一帧之前）
  ├─ load_cjk_font(cx)         中文字体
  ├─ 会话恢复                   全局 session + 按项目现场
  └─ cx.open_window(主窗)
       ├─ window_chrome::install_resize   自绘标题栏的四边缩放热区
       ├─ cx.new(|cx| MarkDocs::new(..))
       └─ cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))   ← 窗口根
```

设置窗走同一条：`window_chrome::set_cloaked(true)` → 建 `SettingsWindow` → 包 `Root` →
首帧后摘 cloak 并激活。

`Root` 是窗口级宿主：Dialog、Sheet、Tooltip、通知层都挂在它上面，没有它就调不了
`window.open_dialog`（会 panic `component window state is missing`）。DbGlass 用
`gpui_kit::open_window`（内部也是这一句），MarkDocs 因为保留自绘标题栏，手动包一层，
不换成 kit 的开窗函数。

## 三、crate 划分

```
crates/
  core/   解析、排版、偏移量、索引、导入导出：纯逻辑，可单测，不碰窗口
  app/    视图层：窗口、事件、绘制、持久化
```

`core` 里不含任何 gpui 类型；`app` 里不做 Markdown 语义判断。这条边界是三仓共有的。

## 四、app 层模块

| 模块 | 职责 |
| --- | --- |
| `main.rs` | 进程入口、`MarkDocs` 视图（状态 + 事件分发 + 命令实现） |
| `render.rs` | 主窗骨架：标题栏、菜单、标签、侧栏（项目 / 大纲）、状态栏、浮层 |
| `draw.rs` | 正文自绘 Element：排版结果 → 四边形 / 字形 / 光标 / 选区 |
| `settings.rs` | 设置窗（通用 / 快捷键 / 关于）与窗口生命周期 |
| `window_chrome.rs` | 自绘标题栏的窗口按钮、拖动区、缩放热区、cloak |
| `menu.rs` | 菜单树（文件 / 编辑 / 视图）与子菜单 |
| `theme.rs` / `theme_file.rs` | 明暗与主题文件 |
| `i18n.rs` | 中文 / English + `langs/*.jsonc` 第三方语言 |
| `keymap.rs` | 快捷键定义、自定义与持久化 |
| `persist.rs` | `ui.txt` / `session.txt`：窗口与界面偏好 |
| `update.rs` / `net.rs` / `changelog.rs` | 检查更新、下载、更新日志 |
| `clipboard.rs` | 剪贴板语义（同时写 Markdown 与 `CF_HTML`） |
| `nav.rs` / `outline.rs` / `palette.rs` / `projfind.rs` | 项目树、大纲、快速打开、项目级查找替换 |
| `import.rs` / `export/` / `book_export.rs` | 导入与多形态导出 |
| `book_check.rs` / `disk_diff.rs` / `assets_gc.rs` | 面向 kit 对话框的三个面板：发布前检查、与磁盘对照、未引用图片回收 |
| `link_preview.rs` | 链接目标的一句话摘要（只读本地文件，不联网） |
| `book_export.rs` / `drafts.rs` / `assoc.rs` / `picgo.rs` / `pdf.rs` / `fonts.rs` / `status.rs` / `tab.rs` / `util.rs` / `single.rs` | 其余单一职责模块 |

## 五、与 DbGlass 的差异（有意保留）

| 项 | DbGlass | MarkDocs |
| --- | --- | --- |
| crate 数量 | 每种数据库一个 crate（17 个） | 只有 `app` + `core`：领域单一，按数据库拆没有意义 |
| 窗口根 | `gpui_kit::open_window` | 手动包 `Root`，保留自绘标题栏 |
| 正文区 | 表格 / 表单全部用 kit 组件 | 正文是自绘 `Element`（排版、光标、选区），不上 kit |
| 持久化 | `settings.json` + 窗口几何 | `ui.txt` / `session.txt`（扁平 `key=value`） |

正文区不上 kit 是性能与正确性要求：一万行文档的排版结果要直接变成绘制指令，
经过组件树会多一层布局与 diff，且光标与 IME 的行为必须自己控制。

## 六、迁移到 kit 的阶段

| 阶段 | 内容 | 状态 |
| --- | --- | --- |
| P0 底座 | 引入 gpui-kit、`gpui_kit::init`、主窗与设置窗包 `Root` | 已完成 |
| P1 设置窗表单 | 语言 / 主题样式 / 更新源换 kit 的 `Select`，两个是 / 否项换 `Switch` | 已完成 |
| P2 对话框体系 | 关窗确认、改名、最近打开、代码块语言、导出、关于六处均由 `Root` 托管；菜单是非模态弹层，保留自绘 | 已完成 |
| P3 外围组件 | 侧栏树、标签条、菜单 | 不迁（边界） |
| P4 正文区 | 保持自绘 | 边界 |

P1 的落地方式：新增 `crates/app/src/combo.rs`（一个 `ComboBox` 包住 kit 的
`SelectState` + `Select`，首帧懒建 state、每帧回灌选项与当前值），三处下拉共用它；
字号与行距仍是 `A−/A+`、`−/+` 步进按钮（那是数值增减，不是多选一）；
设置窗与主窗每帧把 kit 的主题按当前明暗切一次，外置主题里的自定义颜色只影响自绘部分。

P2 的落地方式：新增 `crates/app/src/dialogs.rs`，`MarkDocs` 上加 `opened_dialog`，
`render` 开头 `sync_dialog` 把「该显示哪个对话框」对齐到 `Root` 的对话框栈；
遮罩、居中、Esc、点遮罩关闭都由组件库负责，状态真源始终在 `MarkDocs` 上。
菜单（`☰` 的三组面板与主题下拉）是非模态弹层，不迁。

P3 不迁的理由：kit 的 `TabBar` 没有拖动排序、滚轮切换与脏点，「+」也贴不进右边；
`Tree` 的折叠与选中模型对不上大纲折叠、项目树刷新与右键「移动」；`Menu` 换过来会丢掉
Typora 逐项复刻的结构，以及按窗口可用空间算方向的子菜单定位。这三处自绘已成型，
迁过去是重做一遍，收益只是少维护几千行。

每个阶段的验收口径一致：`cargo check` 零警告、`clippy -D warnings` 干净、`cargo test`
全过、带 `MARKDOCS_SETTINGS=1` 启动存活，功能行为与迁移前逐项对齐。
