# 打 Windows 发布包：构建 release → 收进 dist\MarkDocs-<版本>-win64\ → 压成 zip
#
#   .\package.ps1            # 只打包
#   .\package.ps1 -Register  # 打完顺手把 .md 关联指向新包
#
# 产出的目录是"绿色包"：一个 exe，双击即用，不需要安装器。

param([switch]$Register)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$env:Path += ";$env:USERPROFILE\.cargo\bin"
Set-Location $root

# 编译前先让出 exe，否则链接阶段报 os error 5
Get-Process markdocs-app -ErrorAction SilentlyContinue | Stop-Process -Force

$ver = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.*)"' |
    Select-Object -First 1).Matches.Groups[1].Value
if (-not $ver) { throw 'Cargo.toml 里没读到版本号' }

Write-Host "构建 release（$ver）…"
cargo build --release -p markdocs-app
if ($LASTEXITCODE -ne 0) { throw "cargo build 失败：$LASTEXITCODE" }

$exe = Join-Path $root 'target\release\markdocs-app.exe'
if (-not (Test-Path $exe)) { throw "没找到 $exe" }

$name = "MarkDocs-$ver-win64"
$out = Join-Path $root "dist\$name"
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Path $out -Force | Out-Null

Copy-Item $exe (Join-Path $out 'MarkDocs.exe')
Copy-Item (Join-Path $root 'README.md') $out
Copy-Item (Join-Path $root 'CHANGELOG.md') $out
# 附一份简短的使用说明（随包分发，不指向仓库里的相对路径）
@"
MarkDocs $ver（Windows x64 绿色版）

双击 MarkDocs.exe 即用；打开 .md 可以拖进窗口，或用 文件 → 打开（Ctrl+O）。

把 .md 关联到本程序：
    MarkDocs.exe --register      （写 HKCU，当前用户级，不需要管理员）
    MarkDocs.exe --unregister    （还原成原来的关联）

更多快捷键与调试开关见 README.md。
"@ | Set-Content (Join-Path $out '使用说明.txt') -Encoding UTF8

$size = [math]::Round((Get-Item (Join-Path $out 'MarkDocs.exe')).Length / 1MB, 1)
$zip = Join-Path $root "dist\$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path $out -DestinationPath $zip -CompressionLevel Optimal

$zipSize = [math]::Round((Get-Item $zip).Length / 1MB, 1)
Write-Host "exe  $size MB"
Write-Host "zip  $zipSize MB  ->  $zip"

if ($Register) {
    & (Join-Path $out 'MarkDocs.exe') --register
}