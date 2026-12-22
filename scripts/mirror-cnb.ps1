<#
.SYNOPSIS
    把某个已发布的版本镜像到 CNB（cnb.cool/absln/markdocs）：推送分支与 tag，再上传该版本的全部资产和 CNB 版 latest.json。

.DESCRIPTION
    `release.ps1` 管 GitHub，这个脚本管 CNB 那一半，两者可以独立执行。

    CI 里也有同一条链路（.github/workflows/sync-cnb.yml），但它依赖仓库 Secret `CNB_TOKEN`；
    本脚本走发布机的本地令牌，仓库 Secret 没配好时用它可以先把镜像补齐。

    令牌来源（按优先级）：-Token 参数 → 环境变量 CNB_TOKEN → `%USERPROFILE%\.cnb\token`。

.EXAMPLE
    .\scripts\mirror-cnb.ps1 -Tag v0.2.12
    镜像 v0.2.12；dist 里缺的资产会从 GitHub release 下载补齐。

.EXAMPLE
    .\scripts\mirror-cnb.ps1 -Tag v0.2.12 -Dist .\dist -SkipGitHubDownload
    只用本地 dist 里已有的文件，网络不好时用。
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Tag,
    [string]$Dist = 'dist',
    [string]$Repository = 'absln/markdocs',
    [string]$Token,
    [switch]$SkipGitHubDownload
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$ver = $Tag.TrimStart('v')

if (-not $Token) { $Token = $env:CNB_TOKEN }
if (-not $Token) {
    $tokFile = Join-Path $env:USERPROFILE '.cnb\token'
    if (Test-Path $tokFile) { $Token = (Get-Content $tokFile -Raw).Trim() }
}
if (-not $Token) {
    throw '没有 CNB 令牌。设置环境变量 CNB_TOKEN，或写入 ' + (Join-Path $env:USERPROFILE '.cnb\token') + '。'
}

$distDir = Join-Path $root $Dist
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

Write-Host "== 1/4 推送分支和 tag 到 CNB =="
$remote = "https://cnb:$Token@cnb.cool/$Repository.git"
git push $remote 'refs/heads/*:refs/heads/*' --force
if ($LASTEXITCODE -ne 0) { throw '推送分支失败' }
git push $remote --tags --force
if ($LASTEXITCODE -ne 0) { throw '推送 tag 失败' }

Write-Host "== 2/4 准备 $Tag 的资产 =="
$api = "https://api.github.com/repos/$Repository/releases/tags/$Tag"
$rel = Invoke-RestMethod $api -Headers @{ 'User-Agent' = 'markdocs-mirror' } -TimeoutSec 30
$wanted = $rel.assets | Where-Object { $_.name -ne 'latest-gitee.json' }
foreach ($a in $wanted) {
    $out = Join-Path $distDir $a.name
    if ((Test-Path $out) -and (Get-Item $out).Length -eq $a.size) { Write-Host "  已有 $($a.name)"; continue }
    if ($SkipGitHubDownload) { Write-Host "  缺 $($a.name)（已跳过下载）" -ForegroundColor Yellow; continue }
    $ok = $false
    for ($i = 1; $i -le 40; $i++) {
        curl.exe -sSL -C - --max-time 60 -o $out $a.browser_download_url 2>$null | Out-Null
        if ((Test-Path $out) -and (Get-Item $out).Length -eq $a.size) { $ok = $true; break }
        Start-Sleep -Milliseconds 800
    }
    if (-not $ok) { throw "下载失败：$($a.name)" }
    Write-Host "  下载 $($a.name)"
}

$missing = $wanted | Where-Object { -not (Test-Path (Join-Path $distDir $_.name)) -or (Get-Item (Join-Path $distDir $_.name)).Length -ne $_.size }
if ($missing) { throw ('资产不全：' + (($missing | ForEach-Object { $_.name }) -join ', ')) }

Write-Host "== 3/4 生成 CNB 版清单 =="
# 只上传 dist 里属于本版本的资产，别把历史版本混进 manifest
$stage = Join-Path $env:TEMP "cnb-stage-$ver"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null
foreach ($a in $wanted) { Copy-Item (Join-Path $distDir $a.name) $stage -Force }
node tools/release/make-manifest.mjs --dir $stage --tag $Tag --version $ver --base-url "https://cnb.cool/$Repository/-/releases/download/$Tag/" --out (Join-Path $stage 'latest.json')
if ($LASTEXITCODE -ne 0) { throw '生成清单失败' }

$name = if ($rel.name) { $rel.name } else { "MarkDocs $ver" }
$bodyFile = Join-Path $stage 'body.md'
[IO.File]::WriteAllText($bodyFile, $rel.body, [Text.UTF8Encoding]::new($false))

Write-Host "== 3.5/4 清单写进 cnb-manifest 分支 =="
# CNB 的 `latest` 别名不跟新 release 走，客户端读的是这条分支上的文件。
$branchDir = Join-Path $env:TEMP "cnb-manifest-$ver"
if (Test-Path $branchDir) { Remove-Item $branchDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $branchDir | Out-Null
Push-Location $branchDir
try {
    git init -q -b cnb-manifest
    git config user.name 'markdocs-mirror'
    git config user.email 'markdocs-mirror@users.noreply.github.com'
    Copy-Item (Join-Path $stage 'latest.json') 'latest.json' -Force
    git add latest.json
    git commit -qm "manifest for $Tag"
    git push --force "https://cnb:$Token@cnb.cool/$Repository.git" cnb-manifest
    if ($LASTEXITCODE -ne 0) { throw '推送 cnb-manifest 分支失败' }
} finally { Pop-Location }

Write-Host "== 4/4 上传到 CNB =="
$env:CNB_TOKEN = $Token
$env:CNB_REPOSITORY = $Repository
node .github/scripts/sync-cnb-release.mjs --tag $Tag --name $name --body-file $bodyFile --assets-dir $stage
if ($LASTEXITCODE -ne 0) { throw '上传失败' }

Write-Host "完成：https://cnb.cool/$Repository/-/releases/download/$Tag/latest.json" -ForegroundColor Green
