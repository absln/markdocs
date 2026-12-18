param([switch]$Typing, [switch]$Close)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll", SetLastError=true)] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
"@

[W]::SetProcessDPIAware() | Out-Null

function Shot([IntPtr]$hwnd, [string]$out) {
  $r = New-Object W+RECT
  [W]::GetWindowRect($hwnd, [ref]$r) | Out-Null
  $w = $r.Right - $r.Left; $h = $r.Bottom - $r.Top
  $bmp = New-Object System.Drawing.Bitmap($w, $h)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $hdc = $g.GetHdc()
  [W]::PrintWindow($hwnd, $hdc, 2) | Out-Null
  $g.ReleaseHdc($hdc)
  $g.Dispose()
  $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
  Write-Output "saved $out ${w}x${h}"
}

function Key([byte]$vk, [bool]$up) {
  $flags = if ($up) { 2 } else { 0 }
  [W]::keybd_event($vk, 0, [uint32]$flags, [UIntPtr]::Zero)
}

function Type-Ascii([string]$s) {
  foreach ($ch in $s.ToCharArray()) {
    $vk = [byte][System.Char]::ToUpper($ch)
    Key $vk $false; Start-Sleep -Milliseconds 40; Key $vk $true; Start-Sleep -Milliseconds 60
  }
}

# 进程名：debug 构建是 markdocs-app，release 包里的 exe 改名叫 MarkDocs.exe
$names = @('markdocs-app', 'MarkDocs')
$proc = Get-Process -Name $names -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$here*" } | Select-Object -First 1
if (-not $proc) { $proc = Get-Process -Name $names -ErrorAction SilentlyContinue | Select-Object -First 1 }
if (-not $proc) { throw "app not running" }
$hwnd = $proc.MainWindowHandle
[W]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 700

# 默认只截一张静态图；-Typing 时才注入按键（验证真实输入 / Ctrl+S 用）
if (-not $Typing -and -not $Close) {
  Shot $hwnd "$here\shot-saved.png"
  Write-Output ("title = " + (Get-Process -Id $proc.Id).MainWindowTitle)
  exit 0
}

if ($Close) {
  # 发 WM_CLOSE：模拟点右上角关闭，验证未保存时的确认层
  [W]::PostMessage($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Milliseconds 900
  Shot $hwnd "$here\shot-close.png"
  $still = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
  Write-Output ("alive = " + [bool]$still)
  exit 0
}

# 在光标处打几个字符，验证真实按键输入
Type-Ascii "abc"
Start-Sleep -Milliseconds 500
Shot $hwnd "$here\shot-dirty.png"

# Ctrl+S
Key 0x11 $false            # Ctrl down
Start-Sleep -Milliseconds 60
Key 0x53 $false            # S down
Start-Sleep -Milliseconds 60
Key 0x53 $true
Key 0x11 $true
Start-Sleep -Milliseconds 800
Shot $hwnd "$here\shot-saved.png"
Write-Output ("title = " + (Get-Process -Id $proc.Id).MainWindowTitle)