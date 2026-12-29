# 兼容入口：老的打法是 `.\package.ps1`，现在统一到 scripts\release.ps1（三仓库同一份骨架）。
# 保留这个文件只是为了肌肉记忆和脚本里写死的调用不用改；新代码请直接调 scripts\release.ps1。
#
#   .\package.ps1                出 dist\MarkDocs-<ver>-win64.zip（含 .sha256 与 latest.json）
#   .\package.ps1 -SkipBuild     不重新编译，只打包
#   .\package.ps1 -Register      打完顺便注册 .md 关联

[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$Register
)

& (Join-Path $PSScriptRoot 'scripts\release.ps1') -SkipBuild:$SkipBuild -Register:$Register
