<#
.SYNOPSIS
    打 Windows 绿色包：dist\MarkDocs-<版本>-win64.zip 与同名 .sha256。

.DESCRIPTION
    版本号只认 Cargo.toml 里 [workspace.package] 的 version（和自更新读清单的地方是同一个真源）。
    zip 根目录放 MarkDocs.exe + README.md（+ LICENSE，如果有），自更新 helper 就是按这个结构找 exe 的。

.PARAMETER SkipBuild
    跳过 cargo build（已经有 target\release\markdocs-app.exe 时用）。

.PARAMETER Register
    打完顺手把 .md 关联指向新构建的 exe。

.EXAMPLE
    .\package.ps1
    .\package.ps1 -SkipBuild
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$Register
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

# 版本号：只读 [workspace.package] 段，免得被别的 version 行骗到
$cargoToml = Get-Content Cargo.toml -Raw
$m = [regex]::Match($cargoToml, '(?s)\[workspace\.package\](.*?)(\r?\n\[|\Z)')
if (-not $m.Success) { throw 'Cargo.toml 里找不到 [workspace.package]' }
$vm = [regex]::Match($m.Groups[1].Value, 'version\s*=\s*"([^"]+)"')
if (-not $vm.Success) { throw '[workspace.package] 里找不到 version' }
$version = $vm.Groups[1].Value

Write-Host "版本 $version"

if (-not $SkipBuild) {
    if (-not $env:Path.Contains("$env:USERPROFILE\.cargo\bin")) {
        $env:Path += ";$env:USERPROFILE\.cargo\bin"
    }
    # 正在跑的 exe 会让链接失败，先让开
    Get-Process markdocs-app -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 500
    Write-Host 'cargo build --release ...'
    cargo build --release -p markdocs-app
    if ($LASTEXITCODE -ne 0) { throw "cargo build 失败（$LASTEXITCODE）" }
}

$exe = Join-Path $root 'target\release\markdocs-app.exe'
if (-not (Test-Path $exe)) { throw "找不到 $exe，先去掉 -SkipBuild 构建一次" }

$dist = Join-Path $root 'dist'
$stage = Join-Path $dist 'stage'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

Copy-Item $exe (Join-Path $stage 'MarkDocs.exe')
Copy-Item (Join-Path $root 'README.md') (Join-Path $stage 'README.md')
foreach ($extra in @('LICENSE', 'LICENSE.md', 'THIRD-PARTY.md')) {
    $p = Join-Path $root $extra
    if (Test-Path $p) { Copy-Item $p (Join-Path $stage $extra) }
}

$zipName = "MarkDocs-$version-win64.zip"
$zip = Join-Path $dist $zipName
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal
Remove-Item $stage -Recurse -Force

$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
# 格式和 sha256sum 输出一致：<hash>  <文件名>
"$hash  $zipName" | Set-Content (Join-Path $dist "$zipName.sha256") -NoNewline -Encoding ascii

$size = (Get-Item $zip).Length
Write-Host ("包：dist\{0}  {1:N0} 字节" -f $zipName, $size)
Write-Host "sha256：$hash"

# 静态清单出两份，一份一个托管站：客户端先问 Gitee（国内可达），再问 GitHub。
# 两份里的 version / sha256 完全一致，只有下载地址的域不同——这样哪边挂了都能装。
$ghBase = "https://github.com/absln/markdocs/releases/download/v$version"
$gtBase = "https://gitee.com/absln/markdocs/releases/download/v$version"

$json = [ordered]@{
    version    = $version
    url        = "$ghBase/$zipName"
    sha256     = $hash
    sha256_url = "$ghBase/$zipName.sha256"
    size       = $size
}
($json | ConvertTo-Json -Compress) | Set-Content (Join-Path $dist 'latest.json') -NoNewline -Encoding utf8
Copy-Item (Join-Path $dist 'latest.json') (Join-Path $root 'latest.json') -Force

$giteeJson = [ordered]@{
    version    = $version
    url        = "$gtBase/$zipName"
    sha256     = $hash
    sha256_url = "$gtBase/$zipName.sha256"
    size       = $size
}
($giteeJson | ConvertTo-Json -Compress) | Set-Content (Join-Path $dist 'latest-gitee.json') -NoNewline -Encoding utf8
Copy-Item (Join-Path $dist 'latest-gitee.json') (Join-Path $root 'latest-gitee.json') -Force
Write-Host '清单：dist\latest.json + dist\latest-gitee.json（并同步到仓库根）'

if ($Register) {
    & $exe --register
    Write-Host '已把 .md 关联指向新构建'
}