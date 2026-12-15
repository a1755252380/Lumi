param(
    [Parameter(Mandatory = $false)]
    [string]$SourcePath = "",
    [switch]$NoPause
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$TargetSkill = Join-Path $RepoRoot "config\bubble_ai_skill.md"
$BackupSkill = Join-Path $RepoRoot "config\cache\bubble_ai_skill.bak.md"

Write-Host "============================================"
Write-Host "  Lumi (微光) AI 气泡定制 Skill (.md) 导入工具"
Write-Host "============================================"
Write-Host "当前项目根目录：$RepoRoot"
Write-Host ""

$SourcePath = $SourcePath.Trim().Trim('"')
if ([string]::IsNullOrWhiteSpace($SourcePath)) {
    Write-Host "请将自定义的 .md Skill 文件拖入此窗口后按回车（或输入完整路径）："
    $SourcePath = (Read-Host ">").Trim().Trim('"')
}

if ([string]::IsNullOrWhiteSpace($SourcePath)) {
    Write-Host "[错误] 未提供 Markdown 文件路径，已取消。" -ForegroundColor Red
    exit 1
}

if (-not (Test-Path -LiteralPath $SourcePath)) {
    Write-Host "[错误] 找不到文件: $SourcePath" -ForegroundColor Red
    exit 1
}

if ([System.IO.Path]::GetExtension($SourcePath).ToLowerInvariant() -notin @(".md", ".markdown", ".txt")) {
    Write-Host "[警告] 文件扩展名不是 .md/.txt，将继续按 UTF-8 文本读取。" -ForegroundColor Yellow
}

$RawContent = [System.IO.File]::ReadAllText((Resolve-Path -LiteralPath $SourcePath).Path, [System.Text.Encoding]::UTF8)
$CleanContent = $RawContent.TrimStart([char]0xFEFF).Trim()

if ([string]::IsNullOrWhiteSpace($CleanContent)) {
    Write-Host "[错误] 文件内容为空，未导入。" -ForegroundColor Red
    exit 2
}

$CharLen = $CleanContent.Length
Write-Host "[1/3] 已读取 Skill 文档，总字符数：$CharLen"
if ($CharLen -gt 4000) {
    Write-Host "  [提示] 文档超过 4000 字符，Lumi 请求 AI 时会自动截取前 4000 字符以控制 token 消耗。" -ForegroundColor Yellow
}

Write-Host "[2/3] 正在备份已有 Skill（如存在）..."
$CacheDir = Split-Path -Parent $BackupSkill
if (-not (Test-Path -LiteralPath $CacheDir)) {
    New-Item -ItemType Directory -Path $CacheDir -Force | Out-Null
}
if (Test-Path -LiteralPath $TargetSkill) {
    Copy-Item -LiteralPath $TargetSkill -Destination $BackupSkill -Force
    Write-Host "  已备份旧 Skill 至: $BackupSkill"
}

Write-Host "[3/3] 正在写入 config\bubble_ai_skill.md ..."
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$TargetDir = Split-Path -Parent $TargetSkill
if (-not (Test-Path -LiteralPath $TargetDir)) {
    New-Item -ItemType Directory -Path $TargetDir -Force | Out-Null
}
[System.IO.File]::WriteAllText($TargetSkill, $CleanContent + "`r`n", $Utf8NoBom)

Write-Host ""
Write-Host "[完成] 定制 Skill 已导入至 config\bubble_ai_skill.md！" -ForegroundColor Green
Write-Host "       下次 L2 后台补货或 L3 实时生成时会自动加载该 Skill。"
exit 0
