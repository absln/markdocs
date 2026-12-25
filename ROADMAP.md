# MarkDocs 路线图

> 功能现状（已有 / 待开发）见 [`docs/FEATURE_SCOPE.md`](docs/FEATURE_SCOPE.md)，
> 基础架构与 kit 迁移阶段见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)。
> 这里只排「还没做的」：顺序、落点、验收。

## 一、架构线：把外围迁到 gpui-kit

底座已经落地（`gpui_kit::init` + 窗口根 `Root`），剩下的是把自研控件逐个换成 kit 组件。

1. **设置窗表单（P1）**：语言、主题、字号、更新源改用 kit 的 `Select` / `Switch` / `Dialog`，
   行布局照 DbGlass 的分组卡片。落点 `settings.rs`。
2. **对话框体系（P2）**：关于、确认类、输入类统一走 `window.open_dialog` + 每帧 reconcile，
   不再各写一套浮层。落点 `render.rs`、`settings.rs`、新增 `dialogs.rs`。
3. **外围组件（P3）**：侧栏树、标签条、菜单换成 kit 组件。落点 `render.rs`、`menu.rs`、`nav.rs`。

正文区保持自绘（见 `ARCHITECTURE.md` 第五节），不在迁移范围。

## 二、编辑手感

4. **中文 IME 收尾**：候选窗跟随光标、组合态不参与语法显形、`Esc` 取消组合。
5. **查找增强**：反向查找、区分大小写开关。
6. **表格单元格增强**：单元格内行内样式、跨单元格选区逐行高亮。

## 三、窗口与工程

7. **窗口几何持久化**：大小 / 位置 / 最大化写盘，启动时按当前显示器可见区域校验后恢复
   （照 DbGlass 的 `window_geometry`）。
8. **代码块折叠持久化**：折叠集按文档记盘，重开保持。

## 四、写作能力

9. **Mermaid 新图种**：`sequenceDiagram` / `classDiagram` / `gantt` / `pie`，以及 `subgraph` 分组。
10. **公式扩展**：`\begin{aligned}` 等环境、重音符号、`\left(...\right)` 括号自动长高。
11. **导出增强**：导出 HTML 里带上 Mermaid 图与公式渲染。

其余待评估能力（关系图谱、标签分类、云同步、插件运行时、分屏、Canvas 等）见
`docs/FEATURE_SCOPE.md` 第三节。

## 工程债

| 项 | 影响 | 处理 |
| --- | --- | --- |
| `overflow_hidden` 对自绘 `Element` 不生效 | 正文超出可视区靠手动跳过不可见块 | `paint` 前用 `bounds` 过滤，别依赖父级裁剪 |
| `shape_line` 不能含 `\n` | 一行一段的切分必须严谨 | 保留 `debug_assert` 兜底 |
| 物理按键自动化不可靠 | `Ctrl+S` 这类只能间接验证 | 关键路径留 `MARKDOCS_*` 环境变量钩子 |

## 每项功能的固定收尾动作

1. 逻辑进 `markdocs-core`（能单测的部分不许留在视图层）；
2. `examples/roundtrip` 对 `demo*.md` 与 `README.md` 跑一遍，确认没改动的行一个字节都不变；
3. 状态回填 `docs/FEATURE_SCOPE.md`，版本变化写 `docs/CHANGELOG.md`；
4. `git commit` 一条，信息里写清「改了什么 / 怎么验的」。
