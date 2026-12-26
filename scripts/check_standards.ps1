#requires -Version 7.0
# 只检查正式文档。本地计划和预览稿不应成为干净检出的依赖。
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$docs = Join-Path $root 'docs'
$index = Get-Item -LiteralPath (Join-Path $docs 'README.md')
$indexText = Get-Content -Raw -Encoding utf8 -LiteralPath $index.FullName
$files = @($index, (Get-Item -LiteralPath (Join-Path $root 'AGENTS.md')),
    (Get-Item -LiteralPath (Join-Path $root 'build/EMOJI_SCRIPT_IMPORT_GUIDE.md')))
$issues = [Collections.Generic.List[string]]::new()
foreach ($area in 'development', 'components', 'features', 'plugins') {
    foreach ($doc in Get-ChildItem -LiteralPath (Join-Path $docs $area) -Filter '*.md' -File -Recurse) {
        $files += $doc
        $relative = [IO.Path]::GetRelativePath($docs, $doc.FullName).Replace('\', '/')
        if (-not $indexText.Contains("]($relative)")) {
            $issues.Add("docs/README.md 未收录 $relative")
        }
    }
}

$links = 0
foreach ($file in $files) {
    $lineNumber = 0
    $inCode = $false
    foreach ($line in Get-Content -LiteralPath $file.FullName -Encoding utf8) {
        $lineNumber++
        if ($line -match '^\s*(?:```|~~~)') {
            $inCode = -not $inCode
            continue
        }
        if ($inCode) { continue }
        foreach ($link in [regex]::Matches($line, '\]\((?:<([^>]+)>|([^\s)]+))')) {
            $target = ($link.Groups[1].Value + $link.Groups[2].Value).Split('#')[0]
            if (!$target -or $target -match '^(https?://|mailto:)') { continue }
            $links++
            $path = [IO.Path]::GetFullPath([Uri]::UnescapeDataString($target), $file.DirectoryName)
            $relative = [IO.Path]::GetRelativePath($root, $path).Replace('\', '/')
            if ($relative -match '^(\.\./|docs/plans/|Releases/)' -or
                [IO.Path]::IsPathRooted($target) -or !(Test-Path -LiteralPath $path)) {
                $issues.Add("$($file.Name):$lineNumber 无法从项目复用的引用 $target")
            }
        }
    }
}
# 工作区验证命令由 CI 维护，避免文档遗漏串行测试等实际参数。
$testing = Get-Content -LiteralPath (Join-Path $docs 'development/TESTING.md') -Encoding utf8
$workflow = Get-Content -LiteralPath (Join-Path $root '.github/workflows/ci.yml') -Encoding utf8
$commands = $workflow | Where-Object { $_ -match '^\s*cargo (clippy|test) --workspace\b' }
foreach ($command in $commands) {
    if ($testing -cnotcontains $command.Trim()) {
        $issues.Add("TESTING.md 缺少当前 CI 命令 $($command.Trim())")
    }
}
if ($issues.Count) { throw ($issues -join [Environment]::NewLine) }
Write-Host "已核对 $($files.Count) 份文档，$links 处本地引用。"

# 与 Rust 单元测试共用同一组输入。按用户实际入口使用 Windows PowerShell。
$fixture = Join-Path $root 'crates/modules/lumi-island/tests/fixtures/bubble_copy_lengths.json'
$cases = Get-Content -Raw -Encoding utf8 -LiteralPath $fixture | ConvertFrom-Json -AsHashtable
$rules = foreach ($case in $cases.GetEnumerator()) {
    @{ id = $case.Key; pattern = $case.Value }
}
# 最长词块应按标量值选择。12 个非 BMP 字符的 UTF-16 长度比 23 个汉字更大。
$rules += @{ id = 'reject_slot'; pattern = '[lead]' }
$rules += @{ id = 'reject_variable'; pattern = ('光' * 21) + '{period}' }
$eventData = @{ rules = $rules; local_slots = @{ lead = @(('🎧' * 12), ('光' * 23)) } }
$source = New-TemporaryFile
try {
    @{ events = @{ sample = $eventData }; version = '1.1' } | ConvertTo-Json -Depth 10 |
        Set-Content -LiteralPath $source.FullName -Encoding utf8
    $log = & powershell.exe -NoProfile -File (Join-Path $PSScriptRoot 'import_bubble_copy.ps1') -SourcePath $source.FullName -CheckOnly
    if ($LASTEXITCODE -ne 0) { throw "气泡样本校验失败 $log" }
    foreach ($rule in $rules) {
        $warned = ($log -join "`n").Contains("'$($rule.id)'")
        if ($warned -ne $rule.id.StartsWith('reject_')) {
            throw "气泡长度校验与预期不符 $($rule.id) $log"
        }
    }
    Write-Host "已核对 $($rules.Count) 条气泡边界样本。"
} finally {
    Remove-Item -LiteralPath $source.FullName
}
