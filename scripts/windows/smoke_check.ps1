<#
.SYNOPSIS
    Lumi Windows 工程冒烟校验与运行期资源（内存/句柄/CPU）巡检脚本。
.EXAMPLE
    .\scripts\windows\smoke_check.ps1
    运行核心单元测试与静态检查门禁。
.EXAMPLE
    .\scripts\windows\smoke_check.ps1 -MonitorMinutes 10 -SampleSeconds 15
    在冒烟通过后，对运行中的 lumi.exe 持续采样 10 分钟，检查内存与句柄是否存在异常上涨。
#>
param(
    [int]$MonitorMinutes = 0,
    [int]$SampleSeconds = 15,
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
Push-Location $RepoRoot

try {
    if (-not $SkipTests) {
        Write-Host "[1/2] Running core tests (lumi-core, lumi-island, lumi)..." -ForegroundColor Cyan
        cargo test -p lumi-core -p lumi-island -p lumi --quiet
        if ($LASTEXITCODE -ne 0) {
            throw "cargo test failed with exit code $LASTEXITCODE"
        }

        Write-Host "[2/2] Running cargo check (lumi)..." -ForegroundColor Cyan
        cargo check -p lumi --quiet
        if ($LASTEXITCODE -ne 0) {
            throw "cargo check failed with exit code $LASTEXITCODE"
        }
        Write-Host "Smoke tests & check PASSED." -ForegroundColor Green
    }

    if ($MonitorMinutes -gt 0) {
        $samples = [Math]::Max(1, [int](($MonitorMinutes * 60) / [Math]::Max(1, $SampleSeconds)))
        Write-Host "`nMonitoring lumi.exe for $MonitorMinutes min ($samples samples, every ${SampleSeconds}s)..." -ForegroundColor Cyan
        $records = @()
        for ($i = 1; $i -le $samples; $i++) {
            $proc = Get-Process -Name "lumi" -ErrorAction SilentlyContinue | Select-Object -First 1
            if (-not $proc) {
                Write-Warning "Sample ${i}/${samples}: lumi.exe is not running."
            } else {
                $wsMb = [Math]::Round($proc.WorkingSet64 / 1MB, 2)
                $privMb = [Math]::Round($proc.PrivateMemorySize64 / 1MB, 2)
                $cpu = [Math]::Round($proc.CPU, 2)
                $handles = $proc.HandleCount
                $threads = $proc.Threads.Count
                $rec = [PSCustomObject]@{
                    Time = (Get-Date).ToString("HH:mm:ss")
                    WorkingSetMB = $wsMb
                    PrivateMB = $privMb
                    Handles = $handles
                    Threads = $threads
                    CpuSec = $cpu
                }
                $records += $rec
                Write-Host ("[{0}] WS={1}MB Priv={2}MB Handles={3} Threads={4} CPU={5}s" -f $rec.Time, $wsMb, $privMb, $handles, $threads, $cpu)
            }
            if ($i -lt $samples) {
                Start-Sleep -Seconds $SampleSeconds
            }
        }
        if ($records.Count -ge 2) {
            $first = $records[0]
            $last = $records[$records.Count - 1]
            $wsDelta = [Math]::Round($last.WorkingSetMB - $first.WorkingSetMB, 2)
            $handleDelta = $last.Handles - $first.Handles
            Write-Host "`nSummary: WS delta = ${wsDelta}MB, Handle delta = ${handleDelta}" -ForegroundColor Yellow
            if ($handleDelta -gt 100 -or $wsDelta -gt 64) {
                Write-Warning "Potential resource growth detected! Please inspect diagnostics/lumi-diag.log."
            } else {
                Write-Host "Resource usage looks stable." -ForegroundColor Green
            }
        }
    }
} finally {
    Pop-Location
}
