$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$lockPath = Join-Path $projectRoot '.codegraph\writer.pid'
if (-not (Test-Path -LiteralPath $lockPath -PathType Leaf)) { return }

$record = [IO.File]::ReadAllText($lockPath)
$writer = if ($record.Trim() -match '^\d+$') {
    $record.Trim()
} else {
    ($record | ConvertFrom-Json).pid
}
$writerId = 0
if (-not [int]::TryParse([string]$writer, [ref]$writerId) -or $writerId -le 0) {
    throw 'Cannot identify the CodeGraph writer. The lock was kept.'
}

# The PID cannot establish ownership of a live process. Recover stale locks only.
if (Get-Process -Id $writerId -ErrorAction SilentlyContinue) {
    throw "CodeGraph lock PID is still live: $writerId. The lock was kept."
}
if ([IO.File]::ReadAllText($lockPath) -cne $record) {
    throw 'The CodeGraph lock changed. The lock was kept.'
}
Remove-Item -LiteralPath $lockPath
Write-Output 'Removed the stale CodeGraph lock.'
