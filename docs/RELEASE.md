# 发布与更新

自更新链路只有三样东西，名字都不能改：

| 角色 | 位置 |
| --- | --- |
| 版本清单 | `https://raw.githubusercontent.com/absln/markdocs/master/Cargo.toml` 里 `[workspace.package] version` |
| 发布包 | GitHub Release `v<版本>` 下的 `MarkDocs-<版本>-win64.zip` |
| 校验文件 | 同上的 `MarkDocs-<版本>-win64.zip.sha256` |

客户端（`crates/app/src/update.rs`）的顺序是：读清单 → 比版本 → 下 sha256 → 下 zip → 校验 → 等退出后替换 exe →

重启恢复标签。**下载失败就不提示「有新版本」**，所以发版漏了资产只会表现为「检查更新失败」，不会把人引到一个空链接。

## 发一个版本

1. 改 `Cargo.toml` 的 `[workspace.package] version`（唯一的版本真源），`docs/CHANGELOG.md` 补一节。
2. 本地过一遍：`cargo test --workspace`。
3. 提交后打标签并推：

   ```powershell
   git tag v0.2.0
   git push origin master --tags
   ```

4. `.github/workflows/release.yml` 自动跑：测试 → `package.ps1` → 校验「标签 == Cargo.toml 版本」→ 建 Release 并上传 zip 与 `.sha256`。
   标签和版本不一致会直接失败，避免发出去的包和清单对不上。

`master` 上的 `Cargo.toml` 一改，客户端就会认为有新版本；所以**先确认能打包，再改版本号推上去**，或者干脆在补丁分支上调好再合。

## 本地打包

```powershell
.\package.ps1              # 构建 + 出 dist\MarkDocs-<版本>-win64.zip 与 .sha256
.\package.ps1 -SkipBuild   # 已经有 target\release\markdocs-app.exe 时
```

zip 根目录是 `MarkDocs.exe` + `README.md`（+ `LICENSE`），helper 就是按这个结构找 exe 的。

## 演练自更新（不动线上）

用假发布服务器顶掉三个地址即可，不用真的发版：

```powershell
$env:MARKDOCS_UPDATE_URL = 'http://127.0.0.1:18081/Cargo.toml'
$env:MARKDOCS_UPDATE_PKG = 'http://127.0.0.1:18081/MarkDocs-{ver}-win64.zip'
$env:MARKDOCS_UPDATE_SHA = 'http://127.0.0.1:18081/MarkDocs-{ver}-win64.zip.sha256'
$env:MARKDOCS_UPDATE_CHECK = '1'
$env:MARKDOCS_NETLOG = '1'     # 日志写到 %TEMP%\markdocs-net.log
```

## 自动检查

`%APPDATA%\MarkDocs\ui.txt` 里加一行 `update=1`，或设 `MARKDOCS_UPDATE_CHECK=1`，启动 5 秒后静查一次；有新版本只更新状态栏，不弹窗。

## 已知边界

- 只发 Windows x64 绿色包，没有安装器；用户自己解压到哪儿都行。
- 替换依赖 PowerShell（`Expand-Archive`），系统自带；helper 失败时原 exe 保持不动，重启即可重试。
- 更新会重启进程，未保存的标签会被拒绝安装而不是静默丢改动。