<#
.SYNOPSIS
  Measures Kiradock's idle RAM and CPU against the budgets in docs/PROJECT_SCOPE.md §4.

.EXAMPLE
  cargo build --release; .\tools\measure.ps1
  .\tools\measure.ps1 -Exe .\target\debug\kiradock.exe -Seconds 30
#>
param(
    [string]$Exe = "$PSScriptRoot\..\target\release\kiradock.exe",
    [int]$Settle = 3,    # seconds to wait after launch before measuring
    [int]$Seconds = 10   # idle-CPU sampling window
)

$Exe = (Resolve-Path $Exe).Path
$p = Start-Process $Exe -PassThru
try {
    Start-Sleep -Seconds $Settle
    $p.Refresh()

    # CPU: processor time used during the window, as % of the whole machine (all cores).
    $cpuStart = $p.TotalProcessorTime
    Start-Sleep -Seconds $Seconds
    $p.Refresh()
    $cpuUsed = ($p.TotalProcessorTime - $cpuStart).TotalSeconds
    $cpuPct = 100 * $cpuUsed / ($Seconds * [Environment]::ProcessorCount)

    # "Private working set" = the "Memory" column in Task Manager. This is the budgeted number.
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess = $($p.Id)"
    $privateWsMB = $perf.WorkingSetPrivate / 1MB

    [pscustomobject]@{
        'Exe size (MB)'                 = [math]::Round((Get-Item $Exe).Length / 1MB, 2)
        'Private working set (MB)'      = [math]::Round($privateWsMB, 2)
        'Total working set (MB)'        = [math]::Round($p.WorkingSet64 / 1MB, 2)
        'Private bytes / commit (MB)'   = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)
        "Idle CPU over ${Seconds}s (%)" = [math]::Round($cpuPct, 3)
        'Budget: RAM <= 40 MB'          = if ($privateWsMB -le 40) { 'PASS' } else { 'FAIL' }
        'Budget: idle CPU ~0%'          = if ($cpuPct -lt 0.1) { 'PASS' } else { 'FAIL' }
    } | Format-List
}
finally {
    # Close politely (WM_CLOSE) so the app runs its cleanup; force-kill only as a fallback.
    if (-not $p.HasExited) {
        $null = $p.CloseMainWindow()
        if (-not $p.WaitForExit(5000)) { $p.Kill() }
    }
}
