# Baseline/after GUI benchmark: cold start, idle private memory, idle CPU time.
# Usage: powershell -File gui_bench.ps1 -Exe target\release\tiktok-gui.exe -Runs 5
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [int]$Runs = 5,
    [int]$SettleMs = 3000,
    [int]$StartupTimeoutMs = 15000
)

$exePath = (Resolve-Path $Exe).Path
$item = Get-Item $exePath
$results = @()

for ($i = 0; $i -lt $Runs; $i++) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $exePath -PassThru
    $windowMs = $null
    $exited = $false

    while ($sw.ElapsedMilliseconds -lt $StartupTimeoutMs) {
        if ($proc.HasExited) { $exited = $true; break }
        $proc.Refresh()
        if ($proc.MainWindowHandle -ne 0) {
            $windowMs = [int]$sw.ElapsedMilliseconds
            break
        }
        Start-Sleep -Milliseconds 20
    }

    if (-not $exited) {
        Start-Sleep -Milliseconds $SettleMs
        $proc.Refresh()
        $cpuMs = [int]$proc.TotalProcessorTime.TotalMilliseconds
        $working = [int64]$proc.WorkingSet64
        $private = [int64]$proc.PrivateMemorySize64
        $handles = [int]$proc.HandleCount
        $threads = [int]$proc.Threads.Count
        $results += [pscustomobject]@{
            run          = $i + 1
            start_ms     = $windowMs
            idle_cpu_ms  = $cpuMs
            idle_private = $private
            idle_working = $working
            handles      = $handles
            threads      = $threads
        }
        Stop-Process -Id $proc.Id -Force
        try { Wait-Process -Id $proc.Id -Timeout 5 -ErrorAction Stop } catch { }
    } else {
        $results += [pscustomobject]@{
            run = $i + 1; start_ms = $null; idle_cpu_ms = $null
            idle_private = $null; idle_working = $null; handles = $null; threads = $null
        }
    }
}

function Get-Median($values) {
    $sorted = @($values | Where-Object { $null -ne $_ } | Sort-Object)
    if ($sorted.Count -eq 0) { return $null }
    $mid = [int][math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2 -eq 1) { return $sorted[$mid] }
    return [int](($sorted[$mid - 1] + $sorted[$mid]) / 2)
}

[pscustomobject]@{
    exe            = $exePath
    exe_bytes      = $item.Length
    runs           = $results
    median_start_ms      = Get-Median ($results.start_ms)
    median_idle_cpu_ms   = Get-Median ($results.idle_cpu_ms)
    median_idle_private  = Get-Median ($results.idle_private)
    median_idle_working  = Get-Median ($results.idle_working)
    median_handles       = Get-Median ($results.handles)
    median_threads       = Get-Median ($results.threads)
} | ConvertTo-Json -Depth 5
