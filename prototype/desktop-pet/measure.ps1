# 仅测本目录调试程序，四个场景各 12 秒，跳过切换边界。
$ErrorActionPreference = 'Stop'
$process = Start-Process (Join-Path $PSScriptRoot 'target/debug/LumiPet.exe') -ArgumentList '--measure' -WindowStyle Hidden -PassThru
$timer = [Diagnostics.Stopwatch]::StartNew()
$cores = [Environment]::ProcessorCount
$samples = while (!$process.HasExited -and $timer.Elapsed.TotalSeconds -lt 65) {
    Start-Sleep -Milliseconds 500
    $process.Refresh()
    if (!$process.HasExited) {
        [pscustomobject]@{ Time = $timer.Elapsed.TotalSeconds; CPU = $process.CPU; Memory = $process.WorkingSet64 / 1MB; Handles = $process.HandleCount }
    }
}
if (!$process.HasExited -or $process.ExitCode -ne 0) {throw "LumiPet 性能采样未正常完成"}
$offset = $timer.Elapsed.TotalSeconds - 48
$folder=Get-ChildItem -Path $env:TEMP -Filter "LumiPet-smoke-$($process.Id)-*" -Directory | Sort-Object LastWriteTime -Descending | Select-Object -First 1
$timings=Get-Content -LiteralPath (Join-Path $folder.FullName 'timing.txt')
foreach ($index in 0..3) {
    $start = $offset + 12 * $index
    $group = @($samples | Where-Object { $_.Time -gt $start + 2 -and $_.Time -lt $start + 11 })
    if ($group.Count -lt 3) { throw "有效样本不足" }
    $duration = $group[-1].Time - $group[0].Time
    [pscustomobject]@{
        Scene = @('Idle','Bubbles','Hidden','Drag')[$index]
        LogicalProcessors = $cores
        Seconds = [Math]::Round($duration,2)
        CpuPercent = [Math]::Round(100 * ($group[-1].CPU - $group[0].CPU) / ($cores * $duration),3)
        PeakWorkingSetMiB = [Math]::Round(($group | Measure-Object Memory -Maximum).Maximum,2)
        TickP95ms = ($timings[$index] -split ' ')[3]
        Handles = $group[-1].Handles
    }
}
