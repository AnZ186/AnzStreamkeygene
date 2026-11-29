# Capture a screenshot of a running GUI window (verification helper).
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [string]$Out = "shot.png",
    [string]$WorkDir,
    [int]$WaitMs = 5000,
    [int]$SettleMs = 2500,
    [int]$ResizeWidth = 0,
    [int]$ResizeHeight = 0,
    [int]$HoverX = -1,
    [int]$HoverY = -1
)

$exePath = (Resolve-Path $Exe).Path
if (-not $WorkDir) { $WorkDir = Join-Path $env:TEMP ("shot-" + [guid]::NewGuid().ToString("N")) }
New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null
$proc = Start-Process -FilePath $exePath -WorkingDirectory $WorkDir -PassThru

$deadline = [DateTime]::UtcNow.AddMilliseconds($WaitMs)
while ([DateTime]::UtcNow -lt $deadline) {
    $proc.Refresh()
    if ($proc.HasExited) { throw "process exited with $($proc.ExitCode)" }
    if ($proc.MainWindowHandle -ne 0) { break }
    Start-Sleep -Milliseconds 50
}
Start-Sleep -Milliseconds $SettleMs

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Win32Rect {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int x, int y, int w, int h, bool repaint);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
}
"@

$proc.Refresh()
$hwnd = $proc.MainWindowHandle
[Win32Rect]::SetForegroundWindow($hwnd) | Out-Null
if ($ResizeWidth -gt 0 -and $ResizeHeight -gt 0) {
    [Win32Rect]::MoveWindow($hwnd, 40, 40, $ResizeWidth, $ResizeHeight, $true) | Out-Null
    Start-Sleep -Milliseconds 700
}
$pre = New-Object Win32Rect+RECT
[Win32Rect]::GetWindowRect($hwnd, [ref]$pre) | Out-Null
if ($HoverX -ge 0 -and $HoverY -ge 0) {
    [Win32Rect]::SetCursorPos($pre.Left + $HoverX, $pre.Top + $HoverY) | Out-Null
    Start-Sleep -Milliseconds 1200
}
Start-Sleep -Milliseconds 300
$rect = New-Object Win32Rect+RECT
[Win32Rect]::GetWindowRect($hwnd, [ref]$rect) | Out-Null
$w = $rect.Right - $rect.Left
$h = $rect.Bottom - $rect.Top
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bmp.Size)
$outPath = [System.IO.Path]::GetFullPath($Out)
$bmp.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()

Stop-Process -Id $proc.Id -Force
[pscustomobject]@{ png = $outPath; width = $w; height = $h } | ConvertTo-Json
