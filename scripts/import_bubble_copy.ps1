param(
    [Parameter(Mandatory = $false)]
    [string]$SourcePath = "",
    [switch]$NoPause,
    [switch]$CheckOnly
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$TargetAssets = Join-Path $RepoRoot "assets\bubble_copy_l1.json"
$TargetConfig = Join-Path $RepoRoot "config\bubble_copy_l1.json"
$BackupFile = Join-Path $RepoRoot "config\cache\bubble_copy_l1.bak.json"

Write-Host "============================================"
Write-Host "  Lumi (微光) L1 气泡文案 JSON 自动导入工具"
Write-Host "============================================"
Write-Host "当前项目根目录：$RepoRoot"
Write-Host ""

$SourcePath = $SourcePath.Trim().Trim('"')
if ([string]::IsNullOrWhiteSpace($SourcePath)) {
    Write-Host "请将处理好的 .json 文件拖入此窗口后按回车（或直接输入完整路径）："
    $SourcePath = (Read-Host ">").Trim().Trim('"')
}

if ([string]::IsNullOrWhiteSpace($SourcePath)) {
    Write-Host "[错误] 未提供 JSON 文件路径，已取消。" -ForegroundColor Red
    exit 1
}

if (-not (Test-Path -LiteralPath $SourcePath)) {
    Write-Host "[错误] 找不到源文件: $SourcePath" -ForegroundColor Red
    exit 1
}

Write-Host "[1/4] 正在读取并解析 JSON: $SourcePath"
$RawContent = [System.IO.File]::ReadAllText((Resolve-Path -LiteralPath $SourcePath).Path, [System.Text.Encoding]::UTF8)
$RawContent = $RawContent.TrimStart([char]0xFEFF)

try {
    $Pack = $RawContent | ConvertFrom-Json
} catch {
    Write-Host "[错误] JSON 语法解析失败: $($_.Exception.Message)" -ForegroundColor Red
    exit 2
}

if (-not $Pack.events) {
    Write-Host "[错误] 缺少顶层字段 'events'。" -ForegroundColor Red
    exit 3
}

$ValidTones = @("info", "success", "warning", "accent", "neutral")
$ValidStyles = @("quiet", "balanced", "playful")
$ForbiddenWords = @("主人", "作为AI", "作为 AI")

$SharedMap = @{}
if ($Pack.shared_slots) {
    foreach ($p in $Pack.shared_slots.PSObject.Properties) {
        $SharedMap[$p.Name] = @($p.Value)
    }
}

# 对齐 Rust str::chars().count()。代理对算一个标量值，变体选择符单独计数。
function Get-BubbleScalarCount {
    param([string]$Text)
    return [Text.Encoding]::UTF32.GetByteCount($Text) / 4
}

function Expand-SamplePattern {
    param(
        [string]$Pattern,
        [hashtable]$LocalMap,
        [hashtable]$SharedMap,
        [bool]$PickLongest
    )
    $result = $Pattern
    $slotMatches = [regex]::Matches($result, '\[([^\[\]]+)\]')
    foreach ($m in $slotMatches) {
        $key = $m.Groups[1].Value
        $choices = $null
        if ($LocalMap.ContainsKey($key)) {
            $choices = $LocalMap[$key]
        } elseif ($SharedMap.ContainsKey($key)) {
            $choices = $SharedMap[$key]
        }
        if ($choices -and $choices.Count -gt 0) {
            if ($PickLongest) {
                $pick = ($choices | Sort-Object { Get-BubbleScalarCount ([string]$_) } -Descending | Select-Object -First 1)
            } else {
                $pick = $choices[0]
            }
            $result = $result.Replace($m.Value, [string]$pick)
        }
    }
    $result = $result.Replace("{period}", "深夜")
    $result = $result.Replace("{streak_min}", "45")
    $result = $result.Replace("{fullscreen_min}", "15")
    $result = $result.Replace("{cpu_pct}", "92")
    # 与 sanitize_bubble_copy 相同，先替换换行，再裁去两端空白和包裹符号。
    $wrappers = [char[]]@(0x22, 0x27, 0x201C, 0x201D, 0x300C, 0x300D, 0x2022, 0x2D)
    return ($result -replace '[\r\n]', ' ').Trim().Trim($wrappers).Trim()
}

Write-Host "[2/4] 正在校验 Schema、字数上限、违禁词与 Emoji 占比..."
$EventCount = 0
$RuleCount = 0
$WarnCount = 0
$ErrorCount = 0
$SlotItemTotal = 0
$SlotItemWithEmoji = 0

foreach ($evProp in $Pack.events.PSObject.Properties) {
    $EventCount++
    $evKey = $evProp.Name
    $ev = $evProp.Value

    if ($ev.tone -and ($ValidTones -notcontains ([string]$ev.tone).ToLowerInvariant())) {
        Write-Host "  [警告] 事件 '$evKey' 的 tone='$($ev.tone)' 不在标准枚举 ($($ValidTones -join '/'))" -ForegroundColor Yellow
        $WarnCount++
    }
    if ($null -ne $ev.speak_prob) {
        $prob = [double]$ev.speak_prob
        if ($prob -lt 0.0 -or $prob -gt 1.0) {
            Write-Host "  [错误] 事件 '$evKey' 的 speak_prob=$prob 超出 0.0~1.0 范围" -ForegroundColor Red
            $ErrorCount++
        }
    }

    $LocalMap = @{}
    if ($ev.local_slots) {
        foreach ($lp in $ev.local_slots.PSObject.Properties) {
            $vals = @($lp.Value)
            $LocalMap[$lp.Name] = $vals
            foreach ($v in $vals) {
                $s = [string]$v
                if ($s.Length -gt 0) {
                    $SlotItemTotal++
                    if ($s -match '[\uD800-\uDBFF][\uDC00-\uDFFF]|[\u2600-\u27BF]') {
                        $SlotItemWithEmoji++
                    }
                    foreach ($bad in $ForbiddenWords) {
                        if ($s.Contains($bad)) {
                            Write-Host "  [错误] 事件 '$evKey' 词块 '$($lp.Name)' 含违禁词 '$bad': $s" -ForegroundColor Red
                            $ErrorCount++
                        }
                    }
                }
            }
        }
    }

    $rules = @($ev.rules)
    if ($rules.Count -eq 0) {
        Write-Host "  [警告] 事件 '$evKey' 没有配置任何 rules" -ForegroundColor Yellow
        $WarnCount++
        continue
    }

    foreach ($r in $rules) {
        $RuleCount++
        if (-not $r.pattern) {
            Write-Host "  [错误] 事件 '$evKey' 存在缺少 pattern 的规则" -ForegroundColor Red
            $ErrorCount++
            continue
        }
        if ($r.styles) {
            foreach ($st in @($r.styles)) {
                if ($ValidStyles -notcontains ([string]$st).ToLowerInvariant()) {
                    Write-Host "  [警告] 事件 '$evKey' 规则 '$($r.id)' 包含未知性格 '$st'" -ForegroundColor Yellow
                    $WarnCount++
                }
            }
        }
        $longest = Expand-SamplePattern -Pattern ([string]$r.pattern) -LocalMap $LocalMap -SharedMap $SharedMap -PickLongest $true
        $charCount = Get-BubbleScalarCount $longest
        if ($charCount -gt 22) {
            Write-Host "  [警告] 事件 '$evKey' 规则 '$($r.id)' 样本有 $charCount 个 Unicode 标量值 (上限 22): $longest" -ForegroundColor Yellow
            $WarnCount++
        }
        foreach ($bad in $ForbiddenWords) {
            if ($longest.Contains($bad)) {
                Write-Host "  [错误] 事件 '$evKey' 规则 '$($r.id)' 含违禁词 '$bad': $longest" -ForegroundColor Red
                $ErrorCount++
            }
        }
    }
}

$EmojiPct = if ($SlotItemTotal -gt 0) { [math]::Round(($SlotItemWithEmoji * 100.0) / $SlotItemTotal, 1) } else { 0 }
Write-Host "  统计：共 $EventCount 个事件 / $RuleCount 条规则 / 词块含 Emoji 占比 $EmojiPct% / 警告 $WarnCount 条 / 错误 $ErrorCount 条"

if ($ErrorCount -gt 0) {
    Write-Host "[中止] 检测到 $ErrorCount 个严重错误，未写入目标词库。" -ForegroundColor Red
    exit 4
}

if ($CheckOnly) {
    Write-Host "[完成] 仅校验，未写入词库或备份。"
    exit 0
}

Write-Host "[3/4] 正在备份已有词库（如存在）..."
$CacheDir = Split-Path -Parent $BackupFile
if (-not (Test-Path -LiteralPath $CacheDir)) {
    New-Item -ItemType Directory -Path $CacheDir -Force | Out-Null
}
if (Test-Path -LiteralPath $TargetConfig) {
    Copy-Item -LiteralPath $TargetConfig -Destination $BackupFile -Force
    Write-Host "  已备份旧词库至: $BackupFile"
} elseif (Test-Path -LiteralPath $TargetAssets) {
    Copy-Item -LiteralPath $TargetAssets -Destination $BackupFile -Force
    Write-Host "  已备份旧词库至: $BackupFile"
}

Write-Host "[4/4] 正在写入 UTF-8（无 BOM）目标文件..."
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
foreach ($dest in @($TargetAssets, $TargetConfig)) {
    $dir = Split-Path -Parent $dest
    if (-not (Test-Path -LiteralPath $dir)) {
        New-Item -ItemType Directory -Path $dir -Force | Out-Null
    }
    [System.IO.File]::WriteAllText($dest, $RawContent, $Utf8NoBom)
    Write-Host "  已写入: $dest"
}

Write-Host ""
Write-Host "[完成] L1 气泡词库已校验并导入成功！" -ForegroundColor Green
Write-Host "       - 运行时生效：config\bubble_copy_l1.json（重启 Lumi 即生效）"
Write-Host "       - 源码内同步：assets\bubble_copy_l1.json"
exit 0
