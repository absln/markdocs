# 发布与部署契约（FastCompare / DbGlass / MarkDocs 三仓共用）

三款应用是同一套基础架构的三个实例：同样的 crate 分层（`*-core` + `*-app`）、同样的
版本真源、同样的打包步骤、同样的清单格式、同样的 CI/release 两个作业。
**下面这些文件在三仓库里逐字节相同**，改一处就必须三处一起改：

| 文件 | 作用 |
| --- | --- |
| `tools/release/make-manifest.mjs` | 生成 `schema 1` 清单（`latest.json` / `latest-gitee.json`） |
| `.github/workflows/ci.yml` | fmt + clippy（带注解）+ test（带注解）+ audit + Windows release 闸门 |
| `.github/workflows/release.yml` | `build`（编 + 打包，打包逻辑就在这份 workflow 里）→ `publish`（发版 + 提交清单） |

每个仓库只允许在 workflow 顶部的 `env:` 块与 `build`/Package 步骤里的名字处写自己的
App 名与产物名。除此之外不应该有差异。

## 版本真源

只有一处：根 `Cargo.toml` 的 `[workspace.package].version`。
应用内比较、git tag、清单里的 `version`、发布资产名，四处必须是同一个数；
`release.yml` 的 `Check version matches the tag` 会校这一条。

## 产物与命名

只有一个发布目录：**`dist/`**（已进 `.gitignore`）。所有平台的包都往这里摊，文件名自带平台串：

```
<App>-<version>-<platform>.zip        # Windows 绿色包
<App>-<version>-<platform>.tar.gz     # Linux 包（-Archive tar.gz）
<asset>.sha256                        # 与 sha256sum 输出同格式
latest.json                            # 清单（GitHub 下载地址，收全所有平台）
latest-gitee.json                      # 清单（Gitee 下载地址，DbGlass 换成 CNB）
VERSION.txt                            # 本次构建的人读摘要
```

`<platform>` 是 `windows-x64` / `windows-arm64` / `linux-x64` / `linux-arm64`（FastCompare、DbGlass），
MarkDocs 的前两档历史串是 `win64` / `win64-arm64`（老客户端地址模板依赖，不改）。
客户端就是按资产名里的这个子串认领自己那一份，**不要随手改**；匹配时必须要求平台串后面紧跟
`.zip` / `.tar.gz`，否则 `win64` 会把 `win64-arm64` 一起认走。

## 多平台

平台上的一切差异都收敛到 `build.matrix` 的一行（`os` + `platform`）与 `Package` 步骤里的
一个分支（Windows 出 `zip`、Linux/macOS 出 `tar.gz`）：

- `platform` 只影响资产名。
- **同一个版本可以反复跑**：`dist/` 不清空，各平台的包与 `.sha256` 累积并存；
  每跑一次都会重出清单，`make-manifest.mjs` 把 `dist/` 里本版本的所有资产一次收全，
  所以清单天然带多条 `assets`，客户端按平台串自己挑。
- CI 里 `build.matrix` 一条腿一个平台，各传各的 artifact；
  `publish` 用 `download-artifact` 的 `merge-multiple` 合并回 `dist/`，再重出清单——**不能**
  直接用某条腿生成的那份清单，否则只会有自己平台的包。

当前平台覆盖：

| 仓库 | 平台 |
| --- | --- |
| DbGlass | windows-x64、windows-arm64、linux-x64、linux-arm64（UPX + CNB 镜像） |
| FastCompare | windows-x64、windows-arm64、linux-x64、linux-arm64（Linux 腿需 apt 装 GTK/Wayland/X11，见 `release.yml`） |
| MarkDocs | win64、win64-arm64、linux-x64、linux-arm64（资产名仍沿用历史串 `win64`，`win64-arm64` 靠「平台串后紧跟扩展名」与 x64 区分） |

加一条平台 = 矩阵里加一行 + 在那个 runner 上装好系统依赖，workflow 不用改。

Linux 包用 `.tar.gz`（不装 zip 也能解），Windows 包用 `.zip`；客户端按 `PLATFORM` 常量认领自己那一份。
Linux 上替换自身的权限（`chmod +x`、原子改名）尚未实机验证，首次发 Linux 版时需人工装一次确认。

Linux 腿最容易踩的坑（三仓通用）：`rfd`（文件对话框）在 Linux 上要求**恰好开一个**后端特性，
`default-features = false` 却不加 `xdg-portal` 时，它的 `build.rs` 会直接 panic：

```
You need to enable exactly one backend feature: `gtk3`, `gtk4` or `xdg-portal` for x86_64-linux
```

正确写法是 `features = ["xdg-portal"]`（不要 GTK 头文件，Windows/macOS 上该特性只是空编译）。
本仓 app 目前不依赖 rfd；将来引入时照此写。CI 的 Linux 腿会连 GUI 壳一起 `cargo clippy`/`cargo test`。


## 清单格式（schema 1）

```json
{
  "schema": 1,
  "releases": [
    {
      "version": "0.1.4",
      "date": "2026-12-20T00:00:00Z",
      "assets": [
        { "name": "FastCompare-0.1.4-windows-x64.zip",
          "url": "https://github.com/absln/FastCompare/releases/download/v0.1.4/FastCompare-0.1.4-windows-x64.zip",
          "digest": "sha256:…" }
      ]
    }
  ]
}
```

只列本次版本的资产（`make-manifest.mjs` 会按 `-<version>-` 过滤，dist 里留着的历史包不会混进来）。
客户端装之前核对 `digest`，所以换 CDN、走镜像都不影响安全性。

## 信任锚（G3）

**摘要的唯一锚是不可变的 GitHub Release，镜像只做加速。**

- 一个版本的「正版字节」由 `https://github.com/absln/<repo>/releases/download/v<ver>/<asset>.sha256`
  定义：只在打 tag 的流水线里写一次，之后不改，账号受控，是唯一可追责的锚。
- CNB / Gitee / jsDelivr / 任何 CDN 只负责让同样的字节更快到手。它们自报的版本与摘要都不作数：
  镜像滞后 → 只是慢一步；镜像被篡改 → 摘要对不上，拒绝安装并保持旧版本。
- 所以镜像上的清单可以「少」（落后版本），不可以「多」（出现锚上没有的版本）；客户端遇到
  GitHub 侧查不到的版本，按「无更新」处理，不追任何一个镜像独有的版本。
- 现状与目标口径之间的差距记在 `docs/RELEASE-1.0-GATE.md` 的 M2 待办里（下载前以 GitHub 侧
  digest 为准、失败显式报错）。这条是口径的上限，不是已完成的现状，别写着就松掉。

三款应用的解析都在各自 `crates/*-app/src/update.rs`，都吃这份 schema 1；
MarkDocs 还额外兼容 0.2.2 及更早发的那种扁平 `{version,url,sha256_url}`，老用户不会卡住。

## 发一次版

```powershell
# 1. 改版本（唯一真源）
#    Cargo.toml -> [workspace.package] version = "0.1.4"
# 2. 打 tag 推上去，六平台包与清单都交给 CI
git tag -a v0.1.4 -m "MarkDocs 0.1.4"
git push origin v0.1.4
```

**tag 必须打在已推送的主线提交上**（0.4.0、0.5.0 两版都栽过：本地一条没同步 master 的旧线打了 tag，
同一批提交在两条线上各一份，tag 长在死线上）。纪律只有两条：

- 打 tag 前先 `git pull --rebase origin master`，确认 `git log --oneline -1` 就是刚推上去的发布提交；
- 发版收尾核对一次全量 tag 都在主线上，长了分叉立刻重指（重指只改指针，
  GitHub Release 资产与客户端都不受影响）：

```powershell
git fetch origin --tags
git tag --list "v*" | ForEach-Object {
  git merge-base --is-ancestor $_ origin/master
  if ($LASTEXITCODE -ne 0) { Write-Host "不在主线上: $_" }
}
```

`release.yml` 收到 `v*` tag 后：六条腿各编各的包并上传 artifact，三段 `publish` 依次把已产出
的资产发到 GitHub Release、同步到 CNB Release、提交清单回默认分支。
本地不再需要（也没有）出包脚本，要本地产物就直接 `cargo build --release` 手动打包。

## 镜像

- **CNB**（`cnb.cool/absln/markdocs`）：每段发布把本段资产同步到 CNB Release，清单换成 CNB
  下载地址提交回默认分支，仓库镜像与 tag 仍由 CNB 侧从 GitHub 同步。
- 同步在 `publish-stage` 的 `Sync this stage to CNB` 里用 CNB OpenAPI 完成，依赖仓库 secret
  `CNB_TOKEN`；没有这个 secret 时该步骤跳过，清单继续指向 GitHub。
- 客户端读 CNB 默认分支根上的清单：
  `https://cnb.cool/absln/markdocs/-/git/raw/master/latest.json`（匿名可读）。
  别换成 `api.cnb.cool/.../-/git/raw/...`，那个域对匿名请求返回 401。
- 仓库根那份清单的下载地址是 CNB，GitHub Release 里那份仍是 GitHub：两个源各读各的。

## 客户端更新源

两个清单源同权，只差先后。设置 → 关于 → 更新源二选一：**CNB** / GitHub。

- 「自动」= CNB 清单 → GitHub API → release 静态清单 → jsDelivr → `Cargo.toml` 兜底。
  CNB 走腾讯云 CDN，国内几乎不超时，所以排第一。
- **Gitee 不做了**（0.2.10）：`gitee.com/absln/markdocs` 不存在，客户端每次白跑一个 404。
  代码里的 `GITEE_MANIFEST` / `HOST_GITEE` 已删，老 `ui.txt` 里的 `gitee` 一律按「自动」处理。
- 选中某一条只是把它排到最前，连不上仍然按顺序换下一条。
- 选源规则是「取问到的最新的那一份」：某个源说不比本地新时不会就此收工，会继续问后面的源，
  落后的镜像只能把版本抬高、不能把版本拽回去（CNB 镜像滞后时靠 GitHub 那几条兜住）。
- 安装包候选 = 清单里给的地址 + 同版本同名的 GitHub 模板；CNB 清单给 CNB 地址，GitHub 清单给 GitHub 地址。
- 偏好存在 `ui.txt` 的 `source=`，不认识的值一律当「自动」。

## 打包实现只有一处

`release.yml` 的 `Build` + `Package` 步骤是唯一的打包实现：编 `--release`、组装 `stage/`、
压成 `zip` / `tar.gz`、出 `.sha256`。三仓逻辑相同，只有 App 名、可执行文件名、
macOS 的 `packaging/macos/Info.plist` 不同。本地与线上因此天然同构，出问题直接对照 CI 日志。

## 本仓差异（其余按上面的契约）

- 资产名的 Windows 两档沿用历史串 `win64` / `win64-arm64`（`MarkDocs-<ver>-win64.zip` 等），
  别改成 `windows-x64`；Linux 两档是 `linux-x64` / `linux-arm64`，包是 `.tar.gz`。
  客户端 `PLATFORM` 常量与 `asset_is_for_this_platform()` 一起决定认领哪一份——
  判定要求平台串后面紧跟 `.zip` / `.tar.gz`，否则 `win64` 会把 `win64-arm64` 一起认走。
- 仍然同时发布 `<zip>.sha256`：0.2.2 及更早的客户端只会「下清单 → 比版本 → 下 .sha256 → 下 zip」，
  靠这个文件校验；新客户端改成直接读清单里的 `digest`，两代都能跑。
- 清单除 release 资产外还放在仓库根（`latest.json`）：jsDelivr / CNB raw 读根目录那份，
  `publish` 作业负责提交回默认分支。
- 老客户端（≤0.2.2）还能从 `Cargo.toml` 的 `[workspace.package] version` 取版本，
  所以**先确认能打包，再改版本号推上去**，否则 master 一改就等于对外宣布有新版本。
- 发版前（本地）对成书 EPUB 跑一遍官方 epubcheck：`scripts/epubcheck.ps1`。不带参数就验
  `export_demo` 生成的样本（与出包同一份打包代码），带 `-Epub` 可验应用里导出的真实成书；
  工具定位 `-EpubcheckJar` / `EPUBCHECK_JAR` / PATH，安装地址见脚本头注释。非零退出码＝不发货。
## macOS 包

- runner 只能用 **`macos-15`**（Apple Silicon）和 **`macos-15-intel`**（Intel）：
  `macos-14` 报 `The configuration 'macos-14-arm64-us-default' is not supported`，`macos-13` 一直排队。
- macOS 的两条腿**不要写作业级 `if`**：实测在作业级 `if` 里引用 `vars` 上下文会让整个作业被静默跳过
  （`steps=0`、`conclusion=skipped`），换成一个只 `echo` 变量的小工作流验证过。要停 mac 就直接删这两条腿。
- 产物是 `MarkDocs.app` 压的 `tar.gz`（zip 在 CI 的 pwsh 里解包会丢可执行位），平台串是 `mac-arm64` / `mac-x64`。
- 两条 mac 腿**必须串行**（2026-12 实测）：本账户同一时刻只给一台 macOS runner，
  `build-mac-x64` 与 `build-mac-arm64` 并排排队时，后到的那条会排满 15 分钟被 GitHub 置
  `cancelled`（v0.3.1 第一次就是这样两条一起丢，`publish` 靠 `always()` 照样发了 4 平台包）。
  现在 `build-mac-arm64` 带 `needs: [build-mac-x64]`，先后拿机器。
- macOS 腿排队时间可能很长（十几分钟常见）；一旦 `publish` 先结束，排在后面的腿会被判成「作业取消」，
  整条 run 标红。真遇到就先单独发一腿（临时分支只跑一条腿 + `gh release upload`），再补镜像。
- `verify-assets` 作业按 `MarkDocs-<版本>-<平台串>.<zip|tar.gz>` 核六平台包是否齐全，缺一个就
  `::error` 并退出非 0。独立成一个作业（不是塞在 `publish` 里）：缺包只把 run 标红，不影响 `publish` 已发出的包。
- 包没有签名和公证：首次打开要「右键 → 打开」，或到系统设置里放行。
