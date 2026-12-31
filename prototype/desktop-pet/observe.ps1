# 跟踪这一次试用的进程，不读取窗口内容或用户输入，不自动重启或关闭桌宠。
param([Parameter(Mandatory)][int]$PetId)
$ErrorActionPreference='Stop'
$pet=Get-Process -Id $PetId
$expected=(Resolve-Path (Join-Path $PSScriptRoot 'target/debug/LumiPet.exe')).Path
if ($pet.Path -ne $expected) { throw '只支持本目录的 LumiPet 调试程序。' }
$start=$pet.StartTime
$file=Join-Path $PSScriptRoot ("target/p8-{0:yyyyMMdd-HHmmss}-{1}.csv" -f $start,$PetId)
if (Test-Path -LiteralPath $file) { throw '已有本次进程的采样文件。' }
$timer=[Diagnostics.Stopwatch]::StartNew()
$previous=0.0
$cpu=$pet.CPU
$active=0.0
do {
    $pet.Refresh()
    if ($pet.HasExited) {break}
    $now=$timer.Elapsed.TotalSeconds
    $dt=$now-$previous
    $pct=if ($dt -gt 0.5) { [Math]::Round(100*($pet.CPU-$cpu)/([Environment]::ProcessorCount*$dt),3) }
    if ($dt -lt 90) { $active += $dt }
    $previous=$now
    $cpu=$pet.CPU
    [pscustomobject]@{
        ElapsedSeconds=[Math]::Round($now,1)
        ObservedSeconds=[Math]::Round($active,1)
        CPUPercent=$pct
        WorkingMiB=[Math]::Round($pet.WorkingSet64/1MB,2)
        PrivateMiB=[Math]::Round($pet.PrivateMemorySize64/1MB,2)
        Handles=$pet.HandleCount
        Threads=$pet.Threads.Count
    } | Export-Csv -LiteralPath $file -Append -NoTypeInformation
} while ($active -lt 28800 -and $now -lt 43200 -and !$pet.WaitForExit(30000))
