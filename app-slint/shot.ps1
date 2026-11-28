# 让 app-slint 在空闲的那块屏上起来、自己出一张图（#335 的验收方式）。
#
# 不截屏、不抢焦点，理由与做法同 spikes/slint-glass/shot.ps1（这份由它改来）：
# 开发机主屏常有人在用；GDI 截屏在全屏程序、锁屏、DPI 缩放下都会静默产出
# 错图。程序按 KK_WINDOW_POS 开在空闲屏上、`with_active(false)` 不激活，
# 到点用 take_snapshot 自己写 PNG 后退出（见 src/main.rs）。
#
# 用法（在 app-slint/ 下）：
#   & .\shot.ps1 -Out shots/hot.png
#   & .\shot.ps1 -Out shots/hot-scrolled.png -EnvVars @{KK_SCROLL='3'} -SnapshotMs 10000

param(
    [Parameter(Mandatory = $true)][string]$Out,
    [hashtable]$EnvVars = @{},
    [string]$Exe = "target/debug/kilikili-slint.exe",
    # 出图前让它跑多久。背景是动的，太短的话条带还没走开，几张图看着一样。
    [int]$SnapshotMs = 6000,
    [int]$TimeoutSeconds = 60
)

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Win32Place {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
}
"@

# 必须在 AllScreens / GetWindowRect 之前，否则拿到的是逻辑坐标，而
# KK_WINDOW_POS 要的是物理像素。
[void][Win32Place]::SetProcessDPIAware()

# .NET 的「当前目录」和 PowerShell 的 Set-Location **不是一回事**：
# GetFullPath 用的是前者，而 Set-Location 只动后者。宿主进程的起始目录和
# 脚本里 cd 到的目录不一致时，相对路径会静默落到起始目录下（实测这样写出过
# shots/shots/*.png，而脚本照常打印「已写」）。手动同步一下。
[Environment]::CurrentDirectory = (Get-Location).Path
$outPath = [System.IO.Path]::GetFullPath($Out)
$outDir = [System.IO.Path]::GetDirectoryName($outPath)
if (-not (Test-Path $outDir)) { New-Item -ItemType Directory -Path $outDir | Out-Null }
$logPath = [System.IO.Path]::ChangeExtension($outPath, ".log")

# 开在**非主屏**上：主屏是人在用的那块（常跑全屏游戏）。
#
# 不再按「前台窗口在哪块屏」来避让：2026-11-29 撞过——那一刻前台是副屏上的
# 终端而不是游戏，脚本据此判定副屏「有人在用」，把窗口开到了主屏上。前台
# 窗口只说明谁有焦点，不说明人在看哪块屏。
$target = [System.Windows.Forms.Screen]::AllScreens | Where-Object { -not $_.Primary } | Select-Object -First 1
if ($null -eq $target) {
    $target = [System.Windows.Forms.Screen]::PrimaryScreen
    Write-Output "注意：只有一块屏，窗口会开在主屏上（但仍然不抢焦点）"
}
Write-Output "窗口开在=$($target.DeviceName) $($target.Bounds)（非主屏）"

# 先把所有 KK_* 开关清掉：pwsh 同一个会话里 $env: 会留到下一次调用，连着跑
# 几轮时上一轮的开关会静默带进下一轮（slint-glass 那边 2026-11-25 撞过）。
Get-ChildItem Env: | Where-Object { $_.Name -like 'KK_*' } |
    ForEach-Object { Remove-Item "Env:$($_.Name)" }

$env:KK_WINDOW_POS = "$($target.Bounds.X + 40),$($target.Bounds.Y + 40)"
$env:KK_SNAPSHOT = $outPath
$env:KK_SNAPSHOT_MS = "$SnapshotMs"
Write-Output "env KK_WINDOW_POS=$($env:KK_WINDOW_POS)"
foreach ($k in $EnvVars.Keys) {
    Set-Item -Path "Env:$k" -Value $EnvVars[$k]
    Write-Output "env $k=$($EnvVars[$k])"
}

# 程序会在出完图之后自己退出（KK_SNAPSHOT 那条路 quit_event_loop）。
$proc = Start-Process -FilePath $Exe -PassThru -RedirectStandardOutput $logPath
if (-not $proc.WaitForExit($TimeoutSeconds * 1000)) {
    Stop-Process -Id $proc.Id -Force
    throw "超过 $TimeoutSeconds 秒还没退出，已杀掉。看 $logPath"
}

Write-Output "---- 程序输出 ----"
if (Test-Path $logPath) { Get-Content $logPath }
