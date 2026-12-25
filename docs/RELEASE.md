# 发布与部署契约（FastCompare / DbGlass / MarkDocs 三仓共用）

三款应用是同一套基础架构的三个实例：同样的 crate 分层（`*-core` + `*-app`）、同样的
版本真源、同样的打包脚本、同样的清单格式、同样的 CI/release 两个作业。
**下面这些文件在三仓库里逐字节相同**，改一处就必须三处一起改：

| 文件 | 作用 |
| --- | --- |
| `tools/release/make-manifest.mjs` | 生成 `schema 1` 清单（`latest.json` / `latest-gitee.json`） |
| `scripts/release.ps1` | 本地一条命令出包（编译 → 打包 → 清单 → 可选打 tag 推送） |
| `scripts/ci/locate-fxc.ps1` | CI 上找 Windows SDK 的 `fxc.exe`（GPUI 的 HLSL 要用）+ 路径重映射 |
| `.github/workflows/ci.yml` | fmt + clippy（带注解）+ test（带注解）+ audit + Windows release 闸门 |
| `.github/workflows/release.yml` | `build`（调 `scripts/release.ps1`）→ `publish`（发版 + 提交清单） |

每个仓库只允许在两处写自己的名字：`scripts/release.ps1` 顶部的 `$cfg`，
以及两个 workflow 顶部的 `env:` 块。除此之外不应该有差异。

## 版本真源

只有一处：根 `Cargo.toml` 的 `[workspace.package].version`。
应用内比较、git tag、清单里的 `version`、发布资产名，四处必须是同一个数；
`release.yml` 的 `Check version matches the tag` 和 `scripts/release.ps1 -Push` 都会校这一条。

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

平台上的一切差异都收敛到两个命令行参数，脚本本身不分支：

```powershell
pwsh -File .\scripts\release.ps1 -Platform win64   -Archive zip
pwsh -File .\scripts\release.ps1 -Platform win64-arm64 -Archive zip
pwsh -File .\scripts\release.ps1 -Platform linux-x64 -Archive tar.gz
pwsh -File .\scripts\release.ps1 -Platform linux-arm64 -Archive tar.gz
```

- `-Platform` 只影响资产名与 `VERSION.txt`，缺省取 `$cfg.Platform`。
- `-Archive` 决定压成 `zip`（`Compress-Archive`）还是 `tar.gz`（`tar -czf`，Windows 自带的 GNU tar 也能跑）。
- **同一个版本可以反复跑**：`dist/` 不清空，各平台的包与 `.sha256` 累积并存；
  每次跑都会重出清单，`make-manifest.mjs` 把 `dist/` 里本版本的所有资产一次收全，
  所以清单天然带多条 `assets`，客户端按平台串自己挑。
- CI 里对应 `release.yml` 的 `build.matrix`：一条腿一个平台，各传各的 artifact；
  `publish` 用 `download-artifact` 的 `merge-multiple` 合并回 `dist/`，再重出清单——**不能**
  直接用某条腿生成的那份清单，否则只会有自己平台的包。

当前平台覆盖：

| 仓库 | 平台 |
| --- | --- |
| DbGlass | windows-x64、windows-arm64、linux-x64、linux-arm64（UPX + CNB 镜像） |
| FastCompare | windows-x64、windows-arm64、linux-x64、linux-arm64（Linux 腿需 apt 装 GTK/Wayland/X11，见 `release.yml`） |
| MarkDocs | win64、win64-arm64、linux-x64、linux-arm64（资产名仍沿用历史串 `win64`，`win64-arm64` 靠「平台串后紧跟扩展名」与 x64 区分） |

加一条平台 = 矩阵里加一行 + 在那个 runner 上装好系统依赖，脚本不用改。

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

三款应用的解析都在各自 `crates/*-app/src/update.rs`，都吃这份 schema 1；
MarkDocs 还额外兼容 0.2.2 及更早发的那种扁平 `{version,url,sha256_url}`，老用户不会卡住。

## 发一次版

```powershell
# 1. 改版本（唯一真源）
#    Cargo.toml -> [workspace.package] version = "0.1.4"
# 2. 出本地包并直接发布
pwsh -File .\scripts\release.ps1 -Push
```

不带 `-Push` 只在本地产出 `dist\` 下的 zip / `.sha256` / 两份清单 / `VERSION.txt`；
带 `-Push` 会校版本 → 打 `v<version>` tag → 推分支与 tag → 由 `release.yml` 出正式 release。

`-SkipBuild` 复用已有 `target\release\` 产物，`-Register` 打完顺手注册文件关联（MarkDocs）。

## 镜像

- **Gitee**：`publish` 作业把 `latest.json` / `latest-gitee.json` 提交回默认分支，
  客户端先读 raw 清单（国内直连 github.com 常常不通），下载地址换成 gitee。
- **CNB**（三仓同一套）：`sync-cnb.yml` + `.github/scripts/sync-cnb-release.mjs`。
  `publish` 之后自动跑 `mirror-cnb`：先把分支与 tag 推到 `cnb.cool/<CNB_REPOSITORY>`，
  再把本次 release 的资产重下一遍、用 CNB 下载地址重出一份 `latest.json`，逐件上传到 CNB release
  （清单最后传，避免 `latest` 先指到还没传完的包）。GitHub 的 release 始终是权威版本：
  这一步失败只是镜像落后，客户端会退回 GitHub 清单，同一个 tag 也可以手动重跑 `Sync to CNB`。

  镜像目标已经建好：FastCompare → `cnb.cool/absln/fastcompare`，MarkDocs → `cnb.cool/absln/markdocs`，
  DbGlass → `cnb.cool/absln/dbglass`（推送不会自动建仓，仓库必须先在 cnb.cool 上存在）。
  本仓的 `sync-cnb.yml` 与 `.github/scripts/sync-cnb-release.mjs` 已经在位，剩下的只是凭据：

  1. 令牌：<https://cnb.cool/profile/token/create> 新建，勾 `repo-code:rw`（推分支与 tag）
     与 `repo-release:rw`（传附件）；少了 `repo-code:rw` 会在 push 时直接报
     `does not have the repo-code:rw scope`；少了 `group-resource:rw` 则无法用开放 API 建仓。
  2. GitHub 仓库 Settings → Secrets and variables → Actions 加 `CNB_TOKEN` = 该令牌；
     可选加变量 `CNB_REPOSITORY` 覆盖默认值 `absln/markdocs`。

  没配 `CNB_TOKEN` 时 `sync-cnb.yml` 只打一条 warning 就跳过，不会把发版拖红。

  补发历史版本：Actions → `Sync to CNB` → Run workflow，填 `tag`（如 `v0.2.5`）；
  或者在任何有网络的机器上本地跑同一条链路——把该 tag 的包和 CNB 版 `latest.json` 放进 `dist/`，然后

  ```
  CNB_TOKEN=<令牌> CNB_REPOSITORY=absln/markdocs node .github/scripts/sync-cnb-release.mjs \
    --tag v0.2.5 --name "..." --assets-dir dist
  ```

  CNB 的两个坑：新建仓库的默认分支是 `main`，而镜像推的是 `master`，开放 API 里没有改默认分支的字段，
  首次接完要去仓库设置把默认分支换成 `master`；根组织下的仓库不能用开放 API 删除，建错了只能去页面删。

## 客户端更新源

两个清单源同权，只差先后。设置 → 关于 → 更新源三选一：**自动（CNB 优先）** / CNB / GitHub。

- 「自动」= CNB 清单 → GitHub API → release 静态清单 → jsDelivr → `Cargo.toml` 兜底。
  CNB 走腾讯云 CDN，国内几乎不超时，所以排第一。
- **Gitee 不做了**（0.2.10）：`gitee.com/absln/markdocs` 不存在，客户端每次白跑一个 404。
  代码里的 `GITEE_MANIFEST` / `HOST_GITEE` 已删，老 `ui.txt` 里的 `gitee` 一律按「自动」处理。
  `latest-gitee.json` 仍然由 `release.ps1` 产出并作为 release 资产上传——那是打包契约的一部分，
  三仓共用同一份脚本，客户端已经不再读它。
- 选中某一条只是把它排到最前，连不上仍然按顺序换下一条。
- 选源规则是「取问到的最新的那一份」：某个源说不比本地新时不会就此收工，会继续问后面的源，
  落后的镜像只能把版本抬高、不能把版本拽回去（CNB 镜像滞后时靠 GitHub 那几条兜住）。
- 安装包候选同样 CNB → GitHub 依次试，清单里给的地址永远排第一。
- 偏好存在 `ui.txt` 的 `source=`，不认识的值一律当「自动」。

## 本地与 CI 必须同构

`scripts/release.ps1` 是唯一的打包实现：本地跑它、CI 的 `build` 作业也跑它。
所以本地包和 CI 包同名、同结构、同摘要口径，出问题可以直接对照。
不要在 workflow 里另写一段打包 PowerShell——那是上一代的写法，已经清掉了。

## 本仓差异（其余按上面的契约）

- 资产名的 Windows 两档沿用历史串 `win64` / `win64-arm64`（`MarkDocs-<ver>-win64.zip` 等），
  别改成 `windows-x64`；Linux 两档是 `linux-x64` / `linux-arm64`，包是 `.tar.gz`。
  客户端 `PLATFORM` 常量与 `asset_is_for_this_platform()` 一起决定认领哪一份——
  判定要求平台串后面紧跟 `.zip` / `.tar.gz`，否则 `win64` 会把 `win64-arm64` 一起认走。
- 仍然同时发布 `<zip>.sha256`：0.2.2 及更早的客户端只会「下清单 → 比版本 → 下 .sha256 → 下 zip」，
  靠这个文件校验；新客户端改成直接读清单里的 `digest`，两代都能跑。
- 清单除 release 资产外还放在仓库根（`latest.json` / `latest-gitee.json`）：Gitee raw 与 jsDelivr
  都读根目录那份，`scripts/release.ps1` 的 `CopyManifestToRoot` 负责同步。
- 老客户端（≤0.2.2）还能从 `Cargo.toml` 的 `[workspace.package] version` 取版本，
  所以**先确认能打包，再改版本号推上去**，否则 master 一改就等于对外宣布有新版本。
- `package.ps1` 现在只是 `scripts/release.ps1` 的兼容入口（`-SkipBuild` / `-Register` 照旧可用）。
## 本地镜像 CNB（Secret 没配好时的补救）

CI 的 sync-cnb.yml 需要仓库 Secret CNB_TOKEN。发布机上另有一条不依赖 Secret 的路径：

``powershell
.\scripts\mirror-cnb.ps1 -Tag v0.2.12
``

它推分支与 tag、从 GitHub release 补齐 dist/ 里缺的资产、生成 CNB 版 latest.json 并上传。令牌取 -Token → CNB_TOKEN 环境变量 → %USERPROFILE%\.cnb\token。

只能当补救：四平台产物只有 CI 造得出来（本机 elease.ps1 只出 win64），所以资产下载要绕回 GitHub，网络不好时会缺件。真正的解仍是仓库 Secret。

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
  `::error` 并退出非 0。它排在 `publish` 之后、独立成一个作业（不是塞在 `publish` 里），这样缺包
  只是把 run 标红，`mirror-cnb` 不会因为 `needs.publish.result` 不成立而漏掉 CNB 镜像。
- 包没有签名和公证：首次打开要「右键 → 打开」，或到系统设置里放行。
