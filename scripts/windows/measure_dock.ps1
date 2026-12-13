# 只采集指定宿主的进程计数器，不记录窗口标题或指针轨迹。
param(
    [Parameter(Mandatory)][int]$ProcessId,
    [ValidateRange(1, 86400)][int]$Seconds = 300,
    [ValidateRange(0, 600)][int]$Warmup = 60
)
$ErrorActionPreference = 'Stop'
$hostProcess = Get-Process -Id $ProcessId
if ($hostProcess.ProcessName -ne 'lumi') { throw '请选择 Lumi 宿主进程' }
Start-Sleep -Seconds $Warmup
$hostProcess.Refresh()
$cpu = $hostProcess.CPU
$handles = $hostProcess.HandleCount
$memory = $hostProcess.PrivateMemorySize64
$clock = [Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds $Seconds
$hostProcess.Refresh()
if ($hostProcess.HasExited) { throw '采样过程中宿主已退出' }
[pscustomobject]@{
    Seconds = [math]::Round($clock.Elapsed.TotalSeconds, 2)
    CpuPercent = [math]::Round(100 * ($hostProcess.CPU - $cpu) / $clock.Elapsed.TotalSeconds / [Environment]::ProcessorCount, 3)
    HandleDelta = $hostProcess.HandleCount - $handles
    PrivateMiBDelta = [math]::Round(($hostProcess.PrivateMemorySize64 - $memory) / 1MB, 2)
}
