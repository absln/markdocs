# MarkDocs 0.3.0 实现评审：修改意见与后续需求

> 评审对象：`v0.3.0`（`e227e54`），对照 `docs/PLAN-0.3-TYPORA-PARITY.md` 第一档 P0-1 ~ P0-4。
> 评审结论：P0 四项均已落地，代码质量与测试健康度良好；`cargo test --workspace` 359 项全绿（core 276 + app 83），`cargo clippy --workspace --all-targets` 零告警，发布包 exe 与当前 release 构建哈希一致。
> 本文档只记录**修改需求与建议**，不阻塞 0.3.0 发版；R1 ~ R4 建议作为 0.3.1 首批修复，R5 ~ R6 在本次发布收尾时处理。

---

## 一、修改需求（代码缺陷与健壮性）

### R1【高 · 崩溃风险】CF_HTML 片段提取缺少 UTF-8 字符边界校验

- **位置**：`crates/app/src/clipboard.rs:130` `fragment_of()`
- **现状**：读出 `StartFragment` / `EndFragment` 两个数字后，仅校验 `start >= end || end > payload.len()`，随后直接 `payload[start..end]` 切片。
- **问题**：剪贴板 `CF_HTML` 由外部程序写入，头里的偏移不保证是合法 UTF-8 字符边界（例如某些程序按 UTF-16 码元计数，或 `String::from_utf8_lossy` 替换非法字节后长度变化）。偏移落在汉字多字节中间时 Rust 会直接 panic，导致整个编辑器崩溃。
- **需求**：
  1. 切片前增加 `payload.is_char_boundary(start) && payload.is_char_boundary(end)` 校验，不满足时返回 `None`，由粘贴流程回退到纯文本。
  2. `num()` 对解析出的数字加合理上限（如不超过 `payload.len()`），避免畸形头部的超长数字解析。
- **验收**：新增单测，构造 `StartFragment` 落在汉字中间字节的 payload，`fragment_of` 返回 `None` 且不 panic；现有 3 条 `CF_HTML` 单测保持通过。

### R2【中 · 数据丢失】Windows 剪贴板写入失败被静默吞掉

- **位置**：`crates/app/src/clipboard.rs:167` `win::put()`、`:184` `win::write()`、`:73` `clipboard::write()`
- **现状**：`put()` 在 `GlobalAlloc` / `GlobalLock` / `SetClipboardData` 任一环节失败时静默返回；`write()` 在 `EmptyClipboard()` 成功后无条件 `ok = true`。
- **问题**：剪贴板已被清空，但纯文本或 HTML 味道可能没写进去，用户复制后粘不出内容，且没有任何提示或回退。
- **需求**：
  1. `win::put()` 返回 `bool`，准确反映 `SetClipboardData` 结果。
  2. `CF_UNICODETEXT` 写入失败时 `win::write()` 返回 `false`，由上层 `clipboard::write()` 回退到 gpui 的 `write_to_clipboard` 纯文本路径。
  3. `CF_HTML` 写入失败时保留已写入的纯文本味道，不视为整体失败（可选：状态栏给一次非阻塞提示）。
- **验收**：正常复制时两种格式同时存在；注入 `SetClipboardData` 失败时纯文本仍可正常粘贴，不出现空剪贴板。

### R3【中 · 英文写作手感】ASCII 引号无条件配对会破坏缩写词

- **位置**：`crates/core/src/editor.rs:2140` `Editor::typed()`（配对表 `' => '`、`" => "`）及 `pair_backspace()`
- **现状**：ASCII 单/双引号与中文引号一样，无论上下文一律补右符并夹住光标；`pair_backspace()` 也把空的 `''` / `""` 当一对删除。
- **问题**：输入英文 `don't`、`it's` 时会变成 `don''t` 且光标卡在中间；中文全角引号 `「」`、`“”`、`‘’` 不受影响，主要影响中英混排与技术文档。
- **需求**：仅对 ASCII `'` / `"` 增加前置字符判定——光标前一个字符是字母或数字时，不补右符、不包裹选区；中文全角引号与括号逻辑保持不变。或在设置页提供「ASCII 引号自动配对」开关，默认采用上述规则。
- **验收**：单测覆盖 `don't` 输入后仍为 `don't`、词首/行首输入 `'` 仍成对、中文 `「」` 不受影响、空对退格行为一致。

### R4【中 · 粘贴保真】多行纯文本粘贴逐行 `enter()` 会续出多余前缀

- **位置**：`crates/app/src/main.rs:1823` `insert_plain()`
- **现状**：把待插文本按 `\n` 切分，每个换行调用 `editor.enter()`，再逐段 `insert_text()`。
- **问题**：在列表、有序列表、任务或引用块中粘贴多行纯文本时，`enter()` 会自动续上 `- ` / `1. ` / `- [ ] ` / `> ` 前缀，导致粘贴结果每行多出标记；且每个换行各压一条撤销，需要多次 `Ctrl+Z` 才能退回整次粘贴。
- **需求**：多行文本粘贴按「块级整段插入」处理，源文本的每一行不触发列表/引用自动续前缀；整次粘贴压一条撤销（复用现有输入合并或 `Undo::Structure`）。单行粘贴与输入法上屏路径保持不变。
- **验收**：在 `- ` 列表项内粘贴三行纯文本，结果与原文逐行一致、无多余 `- `；`Ctrl+Z` 一次退回；现有中文 IME、查找面板等复用 `insert_plain` 的路径无回归。

---

## 二、发布链路修改意见

### R5【中 · 版本溯源】`VERSION.txt` 的提交号与发布标签不一致

- **位置**：`scripts/release.ps1:79`（`$commit = (git rev-parse --short HEAD)`）、`dist/VERSION.txt`
- **现状**：0.3.0 的 `VERSION.txt` 记为「提交 ae16693」，而 tag `v0.3.0` 实际指向 `e227e54`（ae16693 是 rebase 前的旧哈希）。
- **需求**：打包脚本在打 tag 之后生成 `VERSION.txt`，提交号取 tag 指向的提交（`git rev-parse --short <tag>` 或 CI 的 `GITHUB_SHA`），并同时记录 tag 名；若本地打包早于打 tag，则在 CI 的 publish 阶段重新生成并随 Release 资产更新。
- **验收**：新版本 `VERSION.txt` 中的提交号与 `git rev-parse --short <tag>` 一致。

### R6【低 · 更新窗口】多平台清单汇总前不要提交单平台版本

- **位置**：`latest.json`、`latest-gitee.json`、`.github/workflows/release.yml`
- **现状**：CI 尚未跑完时，本地先写入了只含 `win64` 一个资产的清单与 Gitee 镜像清单；`release.yml` 的 `Regenerate manifests from all assets` 会在全部平台构建完成后覆盖为 6 平台。
- **需求**：确认本次 CI 结束后两个清单均含全部 6 个平台资产，且每条 `digest` 与对应发布资产的 sha256 逐个一致；本地预生成的单平台清单在 CI 汇总完成前不推送到默认分支，避免更新客户端在窗口期只看到 Windows 版本。
- **验收**：CI 完成后 `latest.json` / `latest-gitee.json` 各 6 个资产，摘要全部校验通过。

---

## 三、下一阶段功能需求建议（0.3.1，承接 `PLAN-0.3-TYPORA-PARITY.md`）

1. **自动保存 + 历史版本（第一优先）**：可配置间隔（默认 60s），仅对已命名且有改动的文档触发；**必须收口到现有 `save_to()` 的 mtime/hash 外部冲突校验**，冲突时只提示不覆盖；自动保存成功后清除对应草稿；快照写 `%APPDATA%\MarkDocs\backup\auto\`，与项目替换备份目录口径统一，设置页提供开关、间隔与历史版本入口。
2. **命令面板 `Ctrl+Shift+P`**：基于 `keymap.rs` 的单源动作表做模糊匹配与回车执行；自定义快捷键已在 0.2.22 完成，本项只补命令面板。
3. **查找选项：正则 + 全词匹配**：当前查找与项目替换同步支持 `Aa` / 全词 / 正则三个开关，中文全词边界按 Unicode 词边界处理，非法正则给可读提示。

其余 P1（`[TOC]`、表格结构化操作、图片 alt/缩放/网络图）与 P2 按 `PLAN-0.3-TYPORA-PARITY.md` 顺序排期，不在这次调整。

---

## 四、不变边界

- 本批意见**不阻塞 0.3.0 发布**：R1 ~ R4 作为 0.3.1 首批修复，R5 ~ R6 在本次发版收尾核对。
- 不改动产品定位与数据契约：磁盘 `.md` 仍是唯一权威源，笔记目录不写私有缓存；中文排版、IME 组合态、未编辑块逐字节写回是回归红线。
- 不引入 Pandoc、Node、LaTeX/MathJax 或自定义 CSS 引擎；工具链维持 Rust 1.100.1 + `gpui =0.3.0`。

---

## 五、处置结论（0.3.1 已落地）

| 编号 | 处置 | 落地位置 |
| --- | --- | --- |
| R1 | 已修：`num()` 加上限、切片前 `is_char_boundary` 双检，不合法返回 `None` | `crates/app/src/clipboard.rs` `fragment_of`，新增单测 |
| R2 | 已修：`put()` 返回 `bool`，纯文本写失败回退 gpui | `crates/app/src/clipboard.rs` `win::put` / `win::write` |
| R3 | 已修：ASCII `'` / `"` 前置字符是字母或数字时不配对 | `Editor::typed`，新增单测 |
| R4 | 已修：新增 `Editor::paste_lines`，逐行起普通段落且整次粘贴一条撤销 | `editor.rs` / `main.rs::insert_plain`，新增 3 条单测 |
| R5 | 已修：打 tag 后按 `tag^{commit}` 重写 `dist/VERSION.txt` 的提交号 | `scripts/release.ps1` |
| R6 | 已由 CI 汇总解决：`latest.json` / `latest-gitee.json` 现含 6 平台且摘要一致 | `.github/workflows/release.yml` |

顺带修掉的**既有缺陷**（评审未列、实现 R4 时发现）：`Undo::Structure` 只能换回等长区间，
回车切块、退格并块之后撤销会残留半截重复段落。现在 `Structure` 带 `count`（这一步在 `start` 处留下几个块），
撤销按实际区间换回，块数变化也能退干净。

