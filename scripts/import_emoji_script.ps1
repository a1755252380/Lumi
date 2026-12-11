param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$RawArgs
)

# 兼容转发：统一使用 build\import_emoji_script.ps1 作为单一权威实现
$Target = Join-Path (Split-Path -Parent $PSScriptRoot) "build\import_emoji_script.ps1"
if (-not (Test-Path -LiteralPath $Target)) {
    Write-Host "[错误] 找不到主脚本: $Target" -ForegroundColor Red
    exit 1
}
& $Target @RawArgs
exit $LASTEXITCODE
