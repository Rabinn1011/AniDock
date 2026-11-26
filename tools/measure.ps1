<#
.SYNOPSIS
  Measures Kiradock's idle RAM and CPU against the budgets in docs/PROJECT_SCOPE.md §4.

.EXAMPLE
  cargo build --release; .\tools\measure.ps1
  .\tools\measure.ps1 -Exe .\target\debug\kiradock.exe -Seconds 30
#>
param(
    [string]$Exe = "$PSScriptRoot\..\target\release\kiradock.exe",
    [int]$Settle = 6,    # seconds after launch before measuring (lets the taskbar finish animating into auto-hide)
    [int]$Seconds = 10   # idle-CPU sampling window
)

$Exe = (Resolve-Path $Exe).Path
$p = Start-Process $Exe -PassThru
try {
    Start-Sleep -Seconds $Settle
    $p.Refresh()

    # CPU: processor time used during the window, as % of the whole machine (all cores).
    $cpuStart = $p.TotalProcessorTime
    # GPU: sample this process's GPU engine usage once per second during the same window.
    # (Summed over all engines; the counter only exists once the process has touched the GPU.)
    $gpuSamples = Get-Counter "\GPU Engine(pid_$($p.Id)_*)\Utilization Percentage" `
        -SampleInterval 1 -MaxSamples $Seconds -ErrorAction SilentlyContinue
    if (-not $gpuSamples) { Start-Sleep -Seconds $Seconds }
    $gpuPerSample = @($gpuSamples | ForEach-Object { ($_.CounterSamples | Measure-Object CookedValue -Sum).Sum })
    $gpuAvg = if ($gpuPerSample.Count) { ($gpuPerSample | Measure-Object -Average).Average } else { 0 }
    $gpuMax = if ($gpuPerSample.Count) { ($gpuPerSample | Measure-Object -Maximum).Maximum } else { 0 }
    $p.Refresh()
    $cpuUsed = ($p.TotalProcessorTime - $cpuStart).TotalSeconds
    $cpuPct = 100 * $cpuUsed / ($Seconds * [Environment]::ProcessorCount)

    # "Private working set" = the "Memory" column in Task Manager. This is the budgeted number.
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess = $($p.Id)"
    $privateWsMB = $perf.WorkingSetPrivate / 1MB
    # The crash watchdog is a child kiradock.exe; it counts toward our total footprint.
    $dog = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($p.Id) AND Name = 'kiradock.exe'"
    $dogMB = if ($dog) {
        (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess = $($dog.ProcessId)").WorkingSetPrivate / 1MB
    } else { $null }
    $totalMB = $privateWsMB + [double]$dogMB

    [pscustomobject]@{
        'Exe size (MB)'                 = [math]::Round((Get-Item $Exe).Length / 1MB, 2)
        'Private working set (MB)'      = [math]::Round($privateWsMB, 2)
        'Watchdog private WS (MB)'      = if ($null -ne $dogMB) { [math]::Round($dogMB, 2) } else { 'NOT RUNNING' }
        'Total working set (MB)'        = [math]::Round($p.WorkingSet64 / 1MB, 2)
        'Private bytes / commit (MB)'   = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)
        "Idle CPU over ${Seconds}s (%)" = [math]::Round($cpuPct, 3)
        "Idle GPU avg / max (%)"        = if ($gpuPerSample.Count) { "{0:N2} / {1:N2} ({2} samples)" -f $gpuAvg, $gpuMax, $gpuPerSample.Count } else { 'n/a (GPU counter not found)' }
        'Budget: RAM <= 40 MB (both)'   = if ($totalMB -le 40) { 'PASS' } else { 'FAIL' }
        'Budget: idle CPU ~0%'          = if ($cpuPct -lt 0.1) { 'PASS' } else { 'FAIL' }
        'Budget: idle GPU ~0%'          = if ($gpuAvg -lt 0.1) { 'PASS' } else { 'FAIL' }
    } | Format-List
}
finally {
    # Close politely (WM_CLOSE) so the app runs its cleanup; force-kill only as a fallback.
    if (-not $p.HasExited) {
        $null = $p.CloseMainWindow()
        if (-not $p.WaitForExit(5000)) { $p.Kill() }
    }
    # A force-kill skips Kiradock's taskbar restore; its saved-setting file is then left behind.
    if (Test-Path "$env:LOCALAPPDATA\Kiradock\taskbar-state.txt") { & $Exe --restore-taskbar }
}
