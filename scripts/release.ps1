# 一条命令出发布包（FastCompare / DbGlass / MarkDocs 共用同一份，只改下面的 $cfg）。
#
#   powershell -ExecutionPolicy Bypass -File .\scripts\release.ps1
#   powershell -ExecutionPolicy Bypass -File .\scripts\release.ps1 -Push
#   powershell -ExecutionPolicy Bypass -File .\scripts\release.ps1 -Version 0.1.4 -Push
#
# 不带 -Push：只出本地产物（dist\ 下的 zip、latest.json、latest-gitee.json、VERSION.txt）。
# 带 -Push：先核对 tag 与 Cargo.toml 的 [workspace.package] version 一致，再推分支与 tag，
# 由 .github/workflows/release.yml 出正式 release（CI 里也调这个脚本，本地包与线上包同构）。
#
# 契约见 docs/RELEASE.md。

[CmdletBinding()]
param(
    [string]$Version = "",
    [switch]$Push,
    [switch]$SkipBuild,
    [switch]$Register,
    [string]$Platform = "",
    [ValidateSet('zip', 'tar.gz')]
    [string]$Archive = 'zip',
    # 交叉编译目标（如 aarch64-apple-darwin）：给了就在 Intel 的 mac runner 上出 arm64 包，
    # 产物落在 target/<triple>/release 下，所以下面所有取二进制的路径都跟着 $binRoot 走。
    [string]$Target = '',
    [string]$Notes = ""
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $root

# ===== 各仓库只改这一段 =====================================================
$cfg = @{
    App        = 'MarkDocs'
    Platform   = 'win64'
    Slug       = 'absln/markdocs'
    GiteeSlug  = 'absln/markdocs'
    Packages   = @('markdocs-app')
    ExeMap     = [ordered]@{
        'markdocs-app' = 'MarkDocs'
    }
    Extra      = [ordered]@{
        'README.md' = 'README.md'
        'LICENSE'   = 'LICENSE'
    }
    Readme     = ''
    ReadmeAs   = ''
    CopyManifestToRoot = $true
    RegisterArgs = '--register'
    DistFlat   = $false
    ShaFile    = $true
    KillNames  = @('MarkDocs')
}
# ===========================================================================

function Write-Step($text) { Write-Host "==> $text" -ForegroundColor Cyan }

$App = $cfg.App

# 版本号只认 Cargo.toml 的 [workspace.package]：应用内比较、tag、清单三处必须同一个数。
$cargoToml = Get-Content 'Cargo.toml' -Raw -Encoding utf8
if (-not $Version) {
    $block = [regex]::Match($cargoToml, '(?s)\[workspace\.package\](.*?)\r?\n\[')
    $match = [regex]::Match($block.Groups[1].Value, 'version\s*=\s*"([^"]+)"')
    if (-not $match.Success) { throw 'Cargo.toml 里找不到 [workspace.package] version' }
    $Version = $match.Groups[1].Value
}
$Version = $Version -replace '^v', ''
$tag = "v$Version"
# 平台串可以用 -Platform 覆盖：同一个版本会攒多个平台的包在 dist 里，清单自动收全。
# macOS 传 -Platform mac-arm64 / mac-x64，产物是 `MarkDocs.app` 再压成 tar.gz（tar 才保得住
# 可执行位和 bundle 结构；zip 在 CI 的 pwsh 里解出来会丢执行权限）。
$Platform = if ($Platform) { $Platform } else { $cfg.Platform }
$name = "$App-$Version-$Platform"
# exe 后缀跟着宿主走：Windows 上是 .exe，Linux 上没有
$ext = if ($IsWindows) { '.exe' } else { '' }
Write-Step "版本 $Version（tag $tag，平台 $Platform）"

$commit = (git rev-parse --short HEAD).Trim()
$branch = (git rev-parse --abbrev-ref HEAD).Trim()
$dirty = (git status --porcelain)
if ($dirty) {
    Write-Host '工作区有未提交改动，包里会带上它们：' -ForegroundColor Yellow
    $dirty -split "`n" | Where-Object { $_ } | ForEach-Object { Write-Host "  $_" }
}

foreach ($proc in $cfg.KillNames) {
    Get-Process $proc -ErrorAction SilentlyContinue | Stop-Process -Force
}
if ($cfg.KillNames) { Start-Sleep -Milliseconds 300 }

if (-not $SkipBuild) {
    Write-Step '编译 release'
    # 本机是离线缓存编的；CI 上没有 vendor 目录，必须放它去拉 crate。
    # 注意别写成 `cargo build @offline ...`：`if` 返回 @() 时会被压成 $null，而把标量字符串
    # 直接 splat 进原生命令时 PowerShell 会按字符拆开，cargo 只看到一个 "-"。这里先拼成数组。
    $offlineArgs = if ($env:CI) { @() } else { @('--offline') }
    $buildArgs = @('build') + @($offlineArgs) + @('--release')
    if ($Target) { $buildArgs += @('--target', $Target) }
    foreach ($pkg in $cfg.Packages) { $buildArgs += @('-p', $pkg) }
    cargo @buildArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo build 失败（$LASTEXITCODE）" }
}

$binRoot = if ($Target) { "target/$Target/release" } else { 'target/release' }
$built = "$(Get-Date -Format 'yyyy-MM-dd') · 分支 $branch · 提交 $commit"
$stage = "stage/$name"
if (Test-Path 'stage') { Remove-Item 'stage' -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

# macOS 出的是 .app bundle：可执行文件进 Contents/MacOS，随包文件进 Contents/Resources。
# 其它平台还是「一个可执行文件 + 几个说明文件」的平铺结构。
$isMac = $Platform -like 'mac*'
if ($isMac) {
    $binDir = "$stage/$App.app/Contents/MacOS"
    $resDir = "$stage/$App.app/Contents/Resources"
} else {
    $binDir = $stage
    $resDir = $stage
}
New-Item -ItemType Directory -Force -Path $binDir, $resDir | Out-Null

$produced = @()
foreach ($stem in $cfg.ExeMap.Keys) {
    $from = "$binRoot/$stem$ext"
    $to = "$($cfg.ExeMap[$stem])$ext"
    if (-not (Test-Path $from)) { throw "缺产物：$from" }
    Copy-Item $from "$binDir/$to"
    $produced += $from
}
foreach ($src in $cfg.Extra.Keys) {
    if (-not (Test-Path $src)) {
        Write-Host "跳过缺失的随包文件：$src" -ForegroundColor Yellow
        continue
    }
    Copy-Item $src "$resDir/$($cfg.Extra[$src])"
}

if ($cfg.Readme) {
    $text = Get-Content $cfg.Readme -Raw -Encoding utf8
    $text.Replace('{{BUILD}}', $built) | Set-Content "$stage/$($cfg.ReadmeAs)" -Encoding utf8
}

if ($isMac) {
    # 没有 Info.plist 就不是 bundle：Dock 图标、Cmd+Tab、Retina 缩放全靠它。
    $plist = @"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$App</string>
    <key>CFBundleDisplayName</key><string>$App</string>
    <key>CFBundleExecutable</key><string>$App</string>
    <key>CFBundleIdentifier</key><string>com.absln.markdocs</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$Version</string>
    <key>CFBundleVersion</key><string>$Version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
"@
    # 用无 BOM 的 UTF-8 写：plist 解析器不吃 BOM
    [IO.File]::WriteAllText((Join-Path $stage "$App.app/Contents/Info.plist"), $plist, [Text.UTF8Encoding]::new($false))
}

New-Item -ItemType Directory -Force -Path 'dist' | Out-Null
if ($cfg.DistFlat) {
    foreach ($stem in $cfg.ExeMap.Keys) {
        Copy-Item "$binRoot/$stem$ext" "dist/$($cfg.ExeMap[$stem])$ext" -Force
    }
    if ($cfg.Readme) { Copy-Item "$stage/$($cfg.ReadmeAs)" "dist/$($cfg.ReadmeAs)" -Force }
}

$asset = "dist/$name.$Archive"
if (Test-Path $asset) { Remove-Item $asset -Force }
Write-Step "打包 dist/$name.$Archive"
if ($Archive -eq 'tar.gz') {
    # Windows 自带 GNU tar：绝对路径里的 `C:` 会被当成远程主机，所以进 stage 用相对输出。
    Push-Location $stage
    try { tar -czf "../../dist/$name.$Archive" . ; $tarCode = $LASTEXITCODE } finally { Pop-Location }
    if ($tarCode -ne 0) { throw "tar 打包失败（$tarCode）" }
} else {
    Compress-Archive -Path "$stage/*" -DestinationPath $asset -CompressionLevel Optimal
}

$assetItem = Get-Item $asset
$assetSha = (Get-FileHash $asset -Algorithm SHA256).Hash
if ($cfg.ShaFile) {
    "$assetSha  $($assetItem.Name)" | Set-Content "$asset.sha256" -Encoding ascii
}

# 清单：和 CI 用同一个脚本，保证本地包与线上包同名同摘要口径。
$baseArgs = @('tools/release/make-manifest.mjs', '--dir', 'dist', '--tag', $tag, '--version', $Version)
Write-Step '生成 dist/latest.json'
$ghArgs = $baseArgs + @('--base-url', "https://github.com/$($cfg.Slug)/releases/download/$tag/", '--out', 'dist/latest.json')
node @ghArgs
if ($LASTEXITCODE -ne 0) { throw "make-manifest 失败（$LASTEXITCODE）" }

if ($cfg.GiteeSlug) {
    # 国内网络连不上 github.com：客户端先读 gitee 那份（见各仓 update.rs 的清单源顺序），
    # 版本与 sha256 完全一致，只是下载地址换成 gitee。
    Write-Step '生成 dist/latest-gitee.json'
    $giteeArgs = $baseArgs + @('--base-url', "https://gitee.com/$($cfg.GiteeSlug)/releases/download/$tag/", '--out', 'dist/latest-gitee.json')
    node @giteeArgs
    if ($LASTEXITCODE -ne 0) { throw "make-manifest(gitee) 失败（$LASTEXITCODE）" }
}

if ($cfg.CopyManifestToRoot) {
    Copy-Item 'dist/latest.json' 'latest.json' -Force
    if ($cfg.GiteeSlug) { Copy-Item 'dist/latest-gitee.json' 'latest-gitee.json' -Force }
    Write-Step '清单已同步到仓库根'
}

if ($Register -and $cfg.RegisterArgs) {
    $firstStem = @($cfg.ExeMap.Keys)[0]
    $exeForRegister = "$binRoot/$firstStem$ext"
    Write-Step "注册：$exeForRegister $($cfg.RegisterArgs)"
    & $exeForRegister $cfg.RegisterArgs
}

$lines = @(
    "$App $Version（$Platform）",
    "构建：$built",
    "包：dist/$name.$Archive",
    ''
)
foreach ($stem in $cfg.ExeMap.Keys) {
    $item = Get-Item "$binRoot/$stem$ext"
    $lines += ("{0,-22} {1,12:N0} B  SHA256 {2}" -f "$($cfg.ExeMap[$stem])$ext", $item.Length, (Get-FileHash $item -Algorithm SHA256).Hash)
}
$lines += ("{0,-22} {1,12:N0} B  SHA256 {2}" -f $assetItem.Name, $assetItem.Length, $assetSha)
if ($Notes) { $lines += '', $Notes }
$lines | Set-Content 'dist/VERSION.txt' -Encoding utf8

Write-Host ''
Write-Host "包  dist/$name.$Archive  $($assetItem.Length) B" -ForegroundColor Green
Write-Host "SHA256 $assetSha" -ForegroundColor Green

if (-not $Push) {
    Write-Host ''
    Write-Host '没有 -Push：只出了本地包。要正式发布，加 -Push 重跑（会打 tag 并推上 GitHub）。' -ForegroundColor Yellow
    return
}

# 打 tag 之前再确认一次：tag 与 Cargo.toml 不一致时 CI 会直接失败，不如拦在本地。
if ($cargoToml -notmatch '(?s)\[workspace\.package\].*?version\s*=\s*"' + [regex]::Escape($Version) + '"') {
    throw "Cargo.toml 的 [workspace.package] version 不是 $Version —— 先改版本号再发布"
}

$existing = git tag --list $tag
if ($existing) {
    Write-Host "tag $tag 已存在：跳过创建（要重发先 git tag -d $tag 并删远端 tag）" -ForegroundColor Yellow
} else {
    Write-Step "打 tag $tag"
    git tag -a $tag -m "$App $Version"
    if ($LASTEXITCODE -ne 0) { throw "git tag 失败（$LASTEXITCODE）" }
}

Write-Step "推 $branch 与 $tag 到 origin"
git push origin $branch
if ($LASTEXITCODE -ne 0) { throw "git push 分支失败（$LASTEXITCODE）" }
git push origin $tag
if ($LASTEXITCODE -ne 0) { throw "git push tag 失败（$LASTEXITCODE）" }

# VERSION.txt 里的提交号是「打包那一刻的 HEAD」。本地先打包、再提交、最后才打 tag 时，
# 那个哈希立刻过期（0.3.0 就是 rebase 前的旧哈希）。tag 落定后按 tag 指向的提交重写这一行，
# 说明文件与发布标签才对得上。
$tagCommit = (git rev-parse --short "$tag^{commit}").Trim()
if ($LASTEXITCODE -eq 0 -and $tagCommit) {
    $v = Get-Content 'dist/VERSION.txt' -Raw -Encoding utf8
    $v = [regex]::Replace($v, '(?m)^构建：.*$', "构建：$(Get-Date -Format 'yyyy-MM-dd') · 提交 $tagCommit（tag $tag）")
    Set-Content 'dist/VERSION.txt' -Value $v -Encoding utf8 -NoNewline
    Write-Step "dist/VERSION.txt 的提交号已对齐 tag：$tagCommit"
}

Write-Host ''
Write-Host "已推送。CI 会出 $name.zip 与 latest.json：" -ForegroundColor Green
Write-Host "  https://github.com/$($cfg.Slug)/releases"
