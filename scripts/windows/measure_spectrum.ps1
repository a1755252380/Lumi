# 以同一套进程计数器比较各场景。只读取资源指标，不控制播放或修改用户配置。
param(
    [Parameter(Mandatory)][int]$ProcessId,
    [ValidateSet('off','silent','playing','fullscreen','shared','baseline')][string]$Scenario='baseline',
    [ValidateRange(1,3600)][int]$Seconds=60,
    [ValidateRange(1,20)][int]$Rounds=3,
    [ValidateRange(0,600)][int]$Warmup=15
)
$ErrorActionPreference='Stop'
$target=Get-Process -Id $ProcessId
if ($target.ProcessName -ne 'lumi') { throw '请选择 Lumi 宿主进程' }
Start-Sleep -Seconds $Warmup
for ($round=1; $round -le $Rounds; $round++) {
    $target.Refresh()
    $before=$target.TotalProcessorTime
    $handles=$target.HandleCount
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $samples=while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        Start-Sleep -Milliseconds 1000
        $target.Refresh()
        if ($target.HasExited) {throw '宿主已退出'}
        $gpu=$null
        try {
            $engines=Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE 'pid_$($ProcessId)_%'" -ErrorAction Stop |
                Where-Object { $_.Name.StartsWith("pid_$($ProcessId)_") }
            $gpu=($engines | Measure-Object -Property UtilizationPercentage -Maximum).Maximum
        } catch { $gpu=$null }
        [pscustomobject]@{PrivateMiB=$target.PrivateMemorySize64/1MB;Gpu=$gpu}
    }
    $target.Refresh()
    $gpuSamples=@($samples | Where-Object { $null -ne $_.Gpu })
    [pscustomobject]@{
        Scenario=$Scenario
        Round=$round
        Seconds=[math]::Round($clock.Elapsed.TotalSeconds,2)
        CpuPercent=[math]::Round(100*($target.TotalProcessorTime-$before).TotalSeconds/$clock.Elapsed.TotalSeconds/[Environment]::ProcessorCount,3)
        PrivateMiB=[math]::Round(($samples | Measure-Object -Property PrivateMiB -Average).Average,2)
        BusiestGpuEnginePercent=if ($gpuSamples.Count) {($gpuSamples | Measure-Object -Property Gpu -Average).Average}else{$null}
        HandleDelta=$target.HandleCount-$handles
    }
}
