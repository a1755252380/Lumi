param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$RawArgs
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$BuildDir = $PSScriptRoot
$RepoRoot = Split-Path -Parent $BuildDir
$SideDodgeRegistry = Join-Path $RepoRoot "src\modules\island\side_dodge_scripts.rs"
$TimelineRegistryRs = Join-Path $RepoRoot "src\modules\island\timeline_registry.rs"
$IslandModuleDir = Join-Path $RepoRoot "src\modules\island"
$IslandModRs = Join-Path $IslandModuleDir "mod.rs"
$SceneRs = Join-Path $IslandModuleDir "scene.rs"
$CoreExpressionsRs = Join-Path $RepoRoot "crates\foundation\lumi-core\src\expressions.rs"

$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$CoreIslandFiles = @(
    'mod.rs', 'scene.rs', 'avoidance.rs', 'file_drop.rs',
    'robot_activity.rs', 'side_dodge.rs', 'side_dodge_scripts.rs',
    'timeline_registry.rs', 'declarative_timeline.rs'
)

# 解析传入参数（支持拖拽到 bat，以及内部测试）
$Mode = ""          # add | update | dryrun | list | check
$ForceCategory = "" # side_dodge | random_pool | event_timeline
$InputPaths = New-Object System.Collections.Generic.List[string]

for ($i = 0; $i -lt $RawArgs.Count; $i++) {
    $arg = $RawArgs[$i]
    if ([string]::IsNullOrWhiteSpace($arg)) { continue }
    switch -Regex ($arg) {
        '^(-a|--add)$'        { $Mode = 'add' }
        '^(-u|--update)$'     { $Mode = 'update' }
        '^(-n|--dry-run)$'    { $Mode = 'dryrun' }
        '^(-l|--list)$'       { $Mode = 'list' }
        '^(-c|--check)$'      { $Mode = 'check' }
        '^--category=(.+)$'   { $ForceCategory = $Matches[1].Trim().ToLowerInvariant() }
        default               { $InputPaths.Add($arg) }
    }
}

function ConvertTo-SafeIdent([string]$raw) {
    $id = ($raw.ToLowerInvariant() -replace '[^a-z0-9_]', '_').Trim('_')
    if ($id -match '^[0-9]') { $id = "script_$id" }
    return $id
}

function Format-RustRawString([string]$text) {
    $hashes = "##"
    while ($text.Contains("`"$hashes")) { $hashes += "#" }
    return "r${hashes}`"${text}`"${hashes}"
}

function ConvertTo-PascalIdent([string]$raw) {
    $parts = ($raw -split '[^a-zA-Z0-9]+') | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
    $sb = New-Object System.Text.StringBuilder
    foreach ($p in $parts) {
        [void]$sb.Append($p.Substring(0, 1).ToUpperInvariant())
        if ($p.Length -gt 1) { [void]$sb.Append($p.Substring(1).ToLowerInvariant()) }
    }
    $res = $sb.ToString()
    if ([string]::IsNullOrWhiteSpace($res) -or $res -match '^[0-9]') { return "Timeline$res" }
    return $res
}

function Get-TimelineBaseName([string]$path) {
    $name = [System.IO.Path]::GetFileNameWithoutExtension($path)
    if ($name.EndsWith('.timeline', [System.StringComparison]::OrdinalIgnoreCase)) {
        return $name.Substring(0, $name.Length - 9)
    }
    return $name
}

function Get-KnownExpressions {
    $set = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    if (Test-Path -LiteralPath $CoreExpressionsRs) {
        $text = [System.IO.File]::ReadAllText($CoreExpressionsRs, [System.Text.Encoding]::UTF8)
        $m = [regex]::Match($text, 'pub enum Expression\s*\{([\s\S]*?)\}')
        if ($m.Success) {
            foreach ($line in ($m.Groups[1].Value -split "\r?\n")) {
                $trimmed = $line.Trim().TrimEnd(',')
                if ($trimmed -match '^[A-Z][A-Za-z0-9_]*$') {
                    [void]$set.Add($trimmed)
                    # 同时注册 snake_case 别名（如 LowAlert -> low_alert），对齐 TIMELINE_SPEC.md 3.2 节
                    $snake = ([regex]::Replace($trimmed, '([a-z0-9])([A-Z])', '$1_$2')).ToLowerInvariant()
                    [void]$set.Add($snake)
                }
            }
        }
    }
    return $set
}

$ValidForms = @('state_takeover', 'event_pulse', 'multi_stage', 'combo_gesture', 'scheduled_pool')
$ValidPriorities = @('alert', 'interactive', 'event', 'ambient')
$ValidGestures = @('none', 'wave', 'peace', 'thumbs_up', 'thumbsup', 'heart', 'clap', 'cover', 'chin_rest', 'chinrest', 'raise', 'beat', 'typing', 'beckon', 'push', 'wipe', 'shrug', 'stretch')
$ValidFx = @('none', 'question', 'sweat', 'sparkle', 'spark', 'anger', 'sigh', 'zzz', 'steam', 'dot_green', 'dot_orange', 'dot_green_orange', 'alert_blue', 'scan_line', 'check_green', 'error_red')
$ValidFacings = @('none', 'left', 'right', 'toward_obstacle', 'towardobstacle', 'away_from_obstacle', 'awayfromobstacle', 'toward_cursor', 'towardcursor')
$ValidSignals = @(
    'bubbles_enabled',
    'companion_style', 'video_playing', 'music_playing', 'in_work_hours',
    'avoidance_near', 'avoidance_shifted', 'avoidance_covered',
    'foreground_fullscreen', 'foreground_maximized', 'auth_status', 'camera_on', 'mic_on',
    'dnd_enabled', 'avoidance_side', 'local_minute', 'weekday', 'idle_secs',
    'active_streak_secs', 'typing_streak_secs', 'cursor_rel', 'cursor_speed_px_s',
    'pointer_held_on_robot_ms', 'poke_triggered', 'drag_hovering', 'audio_energy',
    'weather_expression', 'network_online', 'cpu_load_pct', 'current_expression',
    'notify_channel', 'notify_burst_5s', 'clipboard_event', 'clipboard_text_burst_4s',
    'volume_edge', 'last_fullscreen_secs',
    'last_lock_away_secs', 'session_resumed_from_sleep',
    'backspace_burst_2s', 'backspace_hold_ms', 'caps_lock_on', 'caps_alpha_burst_5s',
    'foreground_switch_burst_3s', 'window_shake_active',
    'island_dragging', 'island_drag_vx', 'island_drag_reversals_1500ms', 'island_drag_wall_hit'
)

function Get-TimelineContextFields {
    $set = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    if (Test-Path -LiteralPath $TimelineRegistryRs) {
        $text = [System.IO.File]::ReadAllText($TimelineRegistryRs, [System.Text.Encoding]::UTF8)
        $m = [regex]::Match($text, 'pub\(crate\)\s+struct\s+TimelineContext\s*\{([\s\S]*?)\n\}')
        if ($m.Success) {
            foreach ($line in ($m.Groups[1].Value -split "\r?\n")) {
                if ($line -match '^\s*pub\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*:') {
                    [void]$set.Add($Matches[1])
                }
            }
        }
    }
    if ($set.Count -eq 0) {
        foreach ($s in $ValidSignals) { [void]$set.Add($s) }
    }
    return $set
}

# 检测已定义在 TimelineContext 中、但在宿主 scene.rs / src/ 中疑似仍未接通采集器的信号，用于导入告警。
function Get-UnhookedTimelineSignals {
    $unhooked = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    if (-not (Test-Path -LiteralPath $SceneRs)) { return $unhooked }
    $sceneText = [System.IO.File]::ReadAllText($SceneRs, [System.Text.Encoding]::UTF8)
    $ctxMatch = [regex]::Match($sceneText, 'fn\s+build_timeline_context[\s\S]*?\n    \}')
    if ($ctxMatch.Success) {
        foreach ($line in ($ctxMatch.Value -split "\r?\n")) {
            if ($line -match '^\s*(auth_status|camera_on|mic_on)\s*:\s*(None|false)\s*,') {
                [void]$unhooked.Add($Matches[1])
            }
        }
    }
    $setterMap = @{
        'push_notify_pulse'      = @('notify_channel', 'notify_burst_5s')
        'push_clipboard_pulse'   = @('clipboard_event', 'clipboard_text_burst_4s')
        'push_volume_edge'       = @('volume_edge')
        'push_fullscreen_exit'   = @('last_fullscreen_secs')
        'set_dnd_enabled'        = @('dnd_enabled')
        'set_network_online'     = @('network_online')
        'set_cpu_load_pct'       = @('cpu_load_pct')
    }
    $srcDir = Join-Path $RepoRoot 'src'
    $allSrc = (Get-ChildItem -LiteralPath $srcDir -Recurse -Filter '*.rs' | ForEach-Object {
        [System.IO.File]::ReadAllText($_.FullName, [System.Text.Encoding]::UTF8)
    }) -join "`n"
    foreach ($setter in $setterMap.Keys) {
        $callMatches = [regex]::Matches($allSrc, "\b$([regex]::Escape($setter))\s*\(")
        # 仅命中 `fn <setter>(` 定义本身时视为全项目 0 调用
        if ($callMatches.Count -le 1) {
            foreach ($sig in $setterMap[$setter]) { [void]$unhooked.Add($sig) }
        }
    }
    return $unhooked
}

function Test-RustTimelineContract([string]$rsContent, $spec, [string]$fileLabel) {
    $errors = New-Object System.Collections.Generic.List[string]
    $ctxFields = Get-TimelineContextFields

    # 1. 必须实现 IslandTimeline trait
    $implMatch = [regex]::Match($rsContent, 'impl\s+(?:super::timeline_registry::)?IslandTimeline\s+for\s+([A-Za-z_][A-Za-z0-9_]*)')
    if (-not $implMatch.Success) {
        $errors.Add("未找到 'impl IslandTimeline for <Struct>' 实现")
        return $errors
    }
    $structName = $implMatch.Groups[1].Value

    # 2. 必须实现 Default（供 TimelineRegistry::build_default 自动注册调用 ::default()）
    $hasImplDefault = [regex]::IsMatch($rsContent, "impl\s+(?:std::default::)?Default\s+for\s+$([regex]::Escape($structName))\b")
    $hasDeriveDefault = [regex]::IsMatch($rsContent, "(?ms)#\[derive\([^\]]*\bDefault\b[^\]]*\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?struct\s+$([regex]::Escape($structName))\b")
    if (-not $hasImplDefault -and -not $hasDeriveDefault) {
        $errors.Add("结构体 '$structName' 缺少 Default 实现（请添加 #[derive(Default)] 或 impl Default for $structName）")
    }

    # 3. 拦截已知错误导入路径
    if ([regex]::IsMatch($rsContent, 'lumi_core::expressions::[^;]*(?:\bGesture\b|\bRobotFx\b|\bGestureOverride\b)')) {
        $errors.Add("检测到错误导入路径：Gesture / RobotFx / GestureOverride 不在 lumi_core::expressions 中，请统一从 super::timeline_registry 导入")
    }
    if ([regex]::IsMatch($rsContent, 'lumi_island::robot::')) {
        $errors.Add("请勿依赖 lumi_island::robot::* 内部路径，请统一从 super::timeline_registry 导入")
    }

    # 4. 校验所有 ctx.<field> 访问均存在于当前 TimelineContext
    $unknownFields = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::Ordinal)
    foreach ($fm in [regex]::Matches($rsContent, '\bctx\.([a-zA-Z_][a-zA-Z0-9_]*)\b(?!\s*\()')) {
        $field = $fm.Groups[1].Value
        if (-not $ctxFields.Contains($field)) {
            [void]$unknownFields.Add($field)
        }
    }
    if ($unknownFields.Count -gt 0) {
        $list = ($unknownFields | Sort-Object) -join ', '
        $errors.Add("访问了 TimelineContext 中未定义的信号字段: $list（请先扩展 TimelineContext 与宿主采集器）")
    }
    $unhooked = Get-UnhookedTimelineSignals
    $warnSignals = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::Ordinal)
    foreach ($fm in [regex]::Matches($rsContent, '\bctx\.([a-zA-Z_][a-zA-Z0-9_]*)\b(?!\s*\()')) {
        $field = $fm.Groups[1].Value
        if ($unhooked.Contains($field)) { [void]$warnSignals.Add($field) }
    }
    if ($warnSignals.Count -gt 0) {
        $wlist = ($warnSignals | Sort-Object) -join ', '
        Write-Host "  [信号告警] $fileLabel 使用了当前尚未接通宿主采集器的信号: $wlist（运行时不会自动触发，请先在 scene.rs/app.rs 接入生产端）" -ForegroundColor Yellow
    }

    # 5. JSON 与 RS 配套一致性校验
    if ($null -ne $spec) {
        $jsonId = [string]$spec.id
        $jsonDomain = [string]$spec.trigger_domain
        $idMatch = [regex]::Match($rsContent, 'fn\s+id\s*\(&self\)\s*->\s*&''static\s+str\s*\{\s*"([^"]+)"')
        if ($idMatch.Success -and -not [string]::IsNullOrWhiteSpace($jsonId)) {
            if ($idMatch.Groups[1].Value -ne $jsonId) {
                $errors.Add("JSON 与 RS 不一致：JSON id='$jsonId'，但 RS fn id() 返回 '$($idMatch.Groups[1].Value)'")
            }
        }
        $domMatch = [regex]::Match($rsContent, 'fn\s+trigger_domain\s*\(&self\)\s*->\s*&''static\s+str\s*\{\s*"([^"]+)"')
        if ($domMatch.Success -and -not [string]::IsNullOrWhiteSpace($jsonDomain)) {
            if ($domMatch.Groups[1].Value -ne $jsonDomain) {
                $errors.Add("JSON 与 RS 不一致：JSON trigger_domain='$jsonDomain'，但 RS fn trigger_domain() 返回 '$($domMatch.Groups[1].Value)'")
            }
        }
    } else {
        # 孤立 .rs 必须内嵌合法的 DEFAULT_JSON 元数据，否则必须与同名 .json 成对提供
        $hasEmbeddedJson = [regex]::IsMatch($rsContent, 'pub\s+const\s+DEFAULT_JSON\s*:\s*&str\s*=')
        if (-not $hasEmbeddedJson) {
            $errors.Add("缺少配套的同名 .json 元数据文件（按 TIMELINE_SPEC 6.2 节，自定义 .rs 必须与 <id>.json 成对提供，或已内联 DEFAULT_JSON）")
        }
    }

    return $errors
}

function Collect-JsonFieldValues($node, [string]$fieldName, [System.Collections.Generic.HashSet[string]]$out) {
    if ($null -eq $node) { return }
    if ($node -is [System.Collections.IEnumerable] -and -not ($node -is [string])) {
        foreach ($item in $node) { Collect-JsonFieldValues $item $fieldName $out }
        return
    }
    if ($node -is [PSCustomObject]) {
        foreach ($prop in $node.PSObject.Properties) {
            if ($prop.Name -eq $fieldName -and $prop.Value -is [string] -and -not [string]::IsNullOrWhiteSpace($prop.Value)) {
                [void]$out.Add($prop.Value.Trim())
            } else {
                Collect-JsonFieldValues $prop.Value $fieldName $out
            }
        }
    }
}

function Test-TimelineSpecV1($spec, $knownExprs) {
    $errors = New-Object System.Collections.Generic.List[string]
    $props = $spec.PSObject.Properties.Name
    $isV1 = ($props -contains 'schema_version') -or ($props -contains 'form')
    if (-not $isV1) { return @{ IsV1 = $false; Errors = $errors } }

    if ($spec.schema_version -ne 1) {
        $errors.Add("schema_version 必须为 1（当前: $($spec.schema_version)）")
    }
    if ([string]::IsNullOrWhiteSpace([string]$spec.id) -or ([string]$spec.id -notmatch '^[a-z][a-z0-9_]*$')) {
        $errors.Add("id 必须匹配 ^[a-z][a-z0-9_]*$（当前: '$($spec.id)'）")
    }
    if ([string]::IsNullOrWhiteSpace([string]$spec.trigger_domain)) {
        $errors.Add("缺少必填字段 trigger_domain")
    }
    $formVal = ([string]$spec.form).Trim().ToLowerInvariant()
    if ($ValidForms -notcontains $formVal) {
        $errors.Add("非法 form '$($spec.form)'，合法值: $($ValidForms -join ', ')")
    }
    $prioVal = ([string]$spec.priority).Trim().ToLowerInvariant()
    if ($ValidPriorities -notcontains $prioVal) {
        $errors.Add("非法 priority '$($spec.priority)'，合法值: $($ValidPriorities -join ', ')")
    }

    # 校验 gesture / fx / facing / signal 字典
    $gestures = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    Collect-JsonFieldValues $spec 'gesture' $gestures
    foreach ($g in $gestures) {
        if ($ValidGestures -notcontains $g.ToLowerInvariant()) { $errors.Add("非法 gesture '$g'") }
    }
    $fxs = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    Collect-JsonFieldValues $spec 'fx' $fxs
    foreach ($fx in $fxs) {
        if ($ValidFx -notcontains $fx.ToLowerInvariant()) { $errors.Add("非法 fx '$fx'") }
    }
    $facings = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    Collect-JsonFieldValues $spec 'facing' $facings
    Collect-JsonFieldValues $spec 'default_facing' $facings
    foreach ($fc in $facings) {
        if ($ValidFacings -notcontains $fc.ToLowerInvariant()) { $errors.Add("非法 facing '$fc'") }
    }
    $ctxFields = Get-TimelineContextFields
    $sigs = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    Collect-JsonFieldValues $spec 'signal' $sigs
    Collect-JsonFieldValues $spec 'trigger_signal' $sigs
    $unhooked = Get-UnhookedTimelineSignals
    foreach ($sg in $sigs) {
        if (-not $ctxFields.Contains($sg)) { $errors.Add("未知 TimelineContext 信号 '$sg'") }
        elseif ($unhooked.Contains($sg)) {
            Write-Host "  [信号告警] JSON 使用了当前尚未接通宿主采集器的信号 '$sg'（运行时不会自动触发）" -ForegroundColor Yellow
        }
    }

    # 校验 event_pulse 禁止 duration_ms: null
    if ($formVal -eq 'event_pulse' -and $spec.cases) {
        foreach ($c in $spec.cases) {
            if ($null -eq $c.action -or $null -eq $c.action.duration_ms -or ([int64]$c.action.duration_ms) -le 0) {
                $errors.Add("event_pulse 分支 '$($c.name)' 的 action.duration_ms 必须为正整数（禁止为 null）")
            }
        }
    }

    return @{ IsV1 = $true; Errors = $errors }
}

function Build-DeclarativeTimelineRustSource([string]$safeId, [string]$domain, [string]$jsonRaw) {
    $structName = (ConvertTo-PascalIdent $safeId) + "Timeline"
    $rawLiteral = Format-RustRawString ($jsonRaw.Trim())
    return @"
//! 自动生成的声明式事件线模块（对齐 docs/TIMELINE_SPEC.md v1）：$safeId

use super::declarative_timeline::DeclarativeTimeline;
use super::timeline_registry::{IslandTimeline, TimelineContext, TimelineDirective};

pub const DEFAULT_JSON: &str = $rawLiteral;

pub struct $structName {
    inner: DeclarativeTimeline,
}

impl Default for $structName {
    fn default() -> Self {
        Self {
            inner: DeclarativeTimeline::from_embedded("$safeId", "$domain", DEFAULT_JSON),
        }
    }
}

impl IslandTimeline for $structName {
    fn id(&self) -> &'static str {
        self.inner.id()
    }

    fn trigger_domain(&self) -> &'static str {
        self.inner.trigger_domain()
    }

    fn auto_random(&self) -> bool {
        self.inner.auto_random()
    }

    fn suppress_domains_dyn(&self) -> &[String] {
        self.inner.suppress_domains_dyn()
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.inner.tick(dt_ms, ctx)
    }
}
"@
}

function Test-SideDodgeKeyword([string]$name) {
    $t = $name.ToLowerInvariant()
    $keywords = @(
        'freedom','relief','happy','wave','yawn','flat','zzz','sleep','dizzy',
        'sad','give_up','sigh','angry','anger','frown','hmph','annoyed','struggle',
        'push_effort','tsundere','steam','sparkle','done','think','read_scan',
        'question','surrender','hands_up','sweat','squish','dumpling','shy','blush',
        'look_away','panic','alert','shock','love','heart','wink','curious','peek',
        'glance','fan','low_alert','drop_ready'
    )
    foreach ($kw in $keywords) { if ($t.Contains($kw)) { return $true } }
    return $false
}

function Collect-JsonExpressions($node, [System.Collections.Generic.HashSet[string]]$out) {
    if ($null -eq $node) { return }
    if ($node -is [System.Collections.IEnumerable] -and -not ($node -is [string])) {
        foreach ($item in $node) { Collect-JsonExpressions $item $out }
        return
    }
    if ($node -is [PSCustomObject]) {
        foreach ($prop in $node.PSObject.Properties) {
            if ($prop.Name -eq 'expression' -and $prop.Value -is [string] -and -not [string]::IsNullOrWhiteSpace($prop.Value)) {
                [void]$out.Add($prop.Value.Trim())
            } else {
                Collect-JsonExpressions $prop.Value $out
            }
        }
    }
}

function Report-ExpressionValidation($node, [string]$category, $knownExprs) {
    $used = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    Collect-JsonExpressions $node $used
    if ($used.Count -eq 0) { return }
    $unmapped = New-Object System.Collections.Generic.List[string]
    foreach ($expr in $used) {
        if ($knownExprs.Contains($expr)) { continue }
        if ($category -eq 'side_dodge' -and (Test-SideDodgeKeyword $expr)) { continue }
        $unmapped.Add($expr)
    }
    if ($unmapped.Count -gt 0) {
        Write-Host "  [校验提示] 以下 expression 未直接命中标准 72 个 Expression 枚举: $($unmapped -join ', ')" -ForegroundColor Yellow
        if ($category -eq 'side_dodge') {
            Write-Host "             side_dodge 运行时将回退到 fx/hand_pose 关键词映射，或默认 Expression::Peek。" -ForegroundColor DarkYellow
        } else {
            Write-Host "             请核对 build\EMOJI_SCRIPT_IMPORT_GUIDE.md 中的标准 Expression 枚举表。" -ForegroundColor DarkYellow
        }
    }
}

function Get-MetaProp($obj, [string[]]$names) {
    if ($null -eq $obj -or -not ($obj -is [PSCustomObject])) { return $null }
    $props = $obj.PSObject.Properties.Name
    foreach ($n in $names) { if ($props -contains $n) { return $obj.$n } }
    return $null
}

function Resolve-EventCategory($spec, [bool]$isBundle) {
    if ($ForceCategory) { return $ForceCategory }
    $explicit = [string](Get-MetaProp $spec @('category', 'timeline_kind', 'kind'))
    if (-not [string]::IsNullOrWhiteSpace($explicit)) {
        switch ($explicit.Trim().ToLowerInvariant()) {
            'side_dodge'     { return 'side_dodge' }
            'dodge'          { return 'side_dodge' }
            'random_pool'    { return 'random_pool' }
            'random'         { return 'random_pool' }
            'auto_random'    { return 'random_pool' }
            'event_timeline' { return 'event_timeline' }
            'timeline'       { return 'event_timeline' }
            'state_machine'  { return 'event_timeline' }
        }
    }
    if ($isBundle) { return 'side_dodge' }
    $props = $spec.PSObject.Properties.Name
    $hasScriptId = ($props -contains 'script_id')
    $hasPhases = (($props -contains 'phases' -and $spec.phases -and $spec.phases.Count -gt 0) -or
                  ($props -contains 'timeline' -and $spec.timeline -and $spec.timeline.Count -gt 0))
    if ($hasScriptId -and $hasPhases) { return 'side_dodge' }
    if ((Get-MetaProp $spec @('auto_random')) -eq $true -and -not $hasScriptId) { return 'random_pool' }
    return 'event_timeline'
}

# 根据显式 trigger_domain 或内容语义特征推断触发域（用于检测“名称不同但触发条件相同”的冲突）
function Infer-TriggerDomain([string]$id, $spec, [string]$rsText, [string]$category) {
    if ($category -eq 'side_dodge') {
        if ($id -match 'both|sandwich') { return 'side_dodge_both' }
        return 'side_dodge_single'
    }
    $explicit = [string](Get-MetaProp $spec @('trigger_domain', 'domain'))
    if (-not [string]::IsNullOrWhiteSpace($explicit)) { return $explicit.Trim().ToLowerInvariant() }

    if (-not [string]::IsNullOrWhiteSpace($rsText)) {
        $m = [regex]::Match($rsText, 'fn\s+trigger_domain\s*\([^)]*\)\s*->\s*&''static\s+str\s*\{\s*"([^"]+)"')
        if ($m.Success) { return $m.Groups[1].Value.Trim().ToLowerInvariant() }
    }

    $haystack = ($id + " " + ($spec | ConvertTo-Json -Depth 6 -Compress) + " " + $rsText).ToLowerInvariant()
    if ($haystack -match 'camera_on|mic_on|auth_status|camera_watching|mic_listening|windows hello|privacy_auth') { return 'privacy_auth' }
    if ($haystack -match 'avoidance|avoidance_near|avoidance_shifted|avoidance_covered|squeeze_style|wary.*yielding|relieved') { return 'window_avoidance' }
    if ($haystack -match 'quiet_for|sleeping|yawned_in_quiet|peeked_in_quiet') { return 'quiet_sleep' }
    if ($haystack -match 'active_20m|active_60m|active_90m|fatigue|work_fatigue') { return 'work_fatigue' }
    if ($haystack -match 'focus_typing|typing_think|typing_finish') { return 'focus_typing' }
    if ($haystack -match 'video_playing|video_slacking|watch_delay') { return 'video_watch' }
    if ($haystack -match 'audio_energy|chorus_energy|music_cadence|musicbeat') { return 'music_cadence' }
    if ($haystack -match 'salary|offwork|whole_yuan|coin_rain') { return 'salary_events' }
    if ($haystack -match 'poke_count|poke_combo') { return 'poke_combo' }
    if ($haystack -match 'daydream|random_pool') { return 'daydream_pool' }
    return "custom:$id"
}

function Get-RegisteredTimelineModules {
    $map = @{}
    if (-not (Test-Path -LiteralPath $TimelineRegistryRs)) { return $map }
    $text = [System.IO.File]::ReadAllText($TimelineRegistryRs, [System.Text.Encoding]::UTF8)
    $ms = [regex]::Matches($text, 'super::([a-zA-Z0-9_]+)::([a-zA-Z0-9_]+)')
    foreach ($m in $ms) {
        $map[$m.Groups[1].Value] = $m.Groups[2].Value
    }
    return $map
}

function Register-IntoTimelineRegistry([string]$safeId, [string]$rsContent, [bool]$dryRun) {
    if (-not (Test-Path -LiteralPath $TimelineRegistryRs)) {
        return "未找到 timeline_registry.rs"
    }
    $m = [regex]::Match($rsContent, 'impl\s+(?:super::timeline_registry::)?IslandTimeline\s+for\s+([A-Za-z_][A-Za-z0-9_]*)')
    if (-not $m.Success) {
        return "未实现 IslandTimeline trait（未自动注册到 TimelineRegistry）"
    }
    $structName = $m.Groups[1].Value
    $regText = [System.IO.File]::ReadAllText($TimelineRegistryRs, [System.Text.Encoding]::UTF8)
    $marker = "        // <AUTO_TIMELINES_END>"
    if (-not $regText.Contains($marker)) {
        return "timeline_registry.rs 缺少 AUTO_TIMELINES_END 标记"
    }
    $regCall = "        registry.register(Box::new(super::${safeId}::${structName}::default()));"
    if ($regText -match "super::$([regex]::Escape($safeId))::") {
        if (-not $dryRun) {
            $regText = [regex]::Replace(
                $regText,
                "(?m)^[ \t]*registry\.register\(Box::new\(super::$([regex]::Escape($safeId))::[^\r\n]+\)\);\s*$",
                $regCall
            )
            [System.IO.File]::WriteAllText($TimelineRegistryRs, $regText, $Utf8NoBom)
        }
        return "已自动更新注册 TimelineRegistry ($structName)"
    }
    if (-not $dryRun) {
        $regText = $regText.Replace($marker, "$regCall`r`n$marker")
        [System.IO.File]::WriteAllText($TimelineRegistryRs, $regText, $Utf8NoBom)
    }
    return "已自动注册到 TimelineRegistry ($structName)"
}

function Test-BuiltinScriptExists([string]$registryContent, [string]$scriptId) {
    $escaped = [regex]::Escape($scriptId)
    return ($registryContent -match "(?m)^\s*\(`"$escaped`"\s*,")
}

function Upsert-BuiltinScriptEntry([string]$registryContent, [string]$scriptId, [string]$jsonText, [string]$jsonMarker, [ref]$action) {
    $rawLiteral = Format-RustRawString ($jsonText.Trim())
    $newEntry = "    (`"$scriptId`", $rawLiteral),"
    $escaped = [regex]::Escape($scriptId)

    $patternInclude = "(?m)^[ \t]*\(`"$escaped`"\s*,\s*include_str!\([^\r\n]+\)\s*\)\s*,"
    if ([regex]::IsMatch($registryContent, $patternInclude)) {
        $action.Value = "原地替换(include_str->内联)"
        return [regex]::Replace($registryContent, $patternInclude, [System.Text.RegularExpressions.MatchEvaluator]{ param($m) $newEntry }, 1)
    }
    $patternRaw = "(?ms)^[ \t]*\(`"$escaped`"\s*,\s*r(#+)""[\s\S]*?""\1\s*\)\s*,"
    if ([regex]::IsMatch($registryContent, $patternRaw)) {
        $action.Value = "原地更新"
        return [regex]::Replace($registryContent, $patternRaw, [System.Text.RegularExpressions.MatchEvaluator]{ param($m) $newEntry }, 1)
    }
    $action.Value = "新增插入"
    return $registryContent.Replace($jsonMarker, "$newEntry`r`n$jsonMarker")
}

function Replace-OrInsertRustMod([string]$content, [string]$modName, [string]$rsRaw, [string]$rsMarker, [ref]$action) {
    $indented = ($rsRaw.TrimEnd() -split "\r?\n" | ForEach-Object { if ($_ -eq "") { "" } else { "    $_" } }) -join "`r`n"
    $newModBlock = "#[allow(dead_code, unreachable_patterns, clippy::all)]`r`npub mod $modName {`r`n$indented`r`n}"

    $pattern = "(?m)^(?:#\[allow\([^\r\n]*\)\]\r?\n)?pub mod $([regex]::Escape($modName))\s*\{"
    $match = [regex]::Match($content, $pattern)
    if ($match.Success) {
        $braceStart = $content.IndexOf('{', $match.Index)
        $depth = 0; $endIdx = -1
        for ($idx = $braceStart; $idx -lt $content.Length; $idx++) {
            $ch = $content[$idx]
            if ($ch -eq '{') { $depth++ }
            elseif ($ch -eq '}') { $depth--; if ($depth -eq 0) { $endIdx = $idx; break } }
        }
        if ($endIdx -gt $braceStart) {
            $action.Value = "原地更新"
            return $content.Substring(0, $match.Index) + $newModBlock + $content.Substring($endIdx + 1)
        }
    }
    $action.Value = "新增插入"
    return $content.Replace($rsMarker, "$newModBlock`r`n`r`n$rsMarker")
}

function Inline-JsonIntoRustSource([string]$rsRaw, [string]$jsonText) {
    $rawLiteral = Format-RustRawString ($jsonText.Trim())
    $pattern = 'include_str!\(\s*"[^"]*\.json"\s*\)'
    if ([regex]::IsMatch($rsRaw, $pattern)) {
        return [regex]::Replace($rsRaw, $pattern, [System.Text.RegularExpressions.MatchEvaluator]{ param($m) $rawLiteral })
    }
    $constPattern = '(?ms)^[ \t]*(?:pub\s+)?const\s+(?:DEFAULT_JSON|CONFIG_JSON)\s*:\s*&str\s*=\s*r(#+)"[\s\S]*?"\1\s*;'
    if ([regex]::IsMatch($rsRaw, $constPattern)) {
        return [regex]::Replace($rsRaw, $constPattern, [System.Text.RegularExpressions.MatchEvaluator]{ param($m) "pub const DEFAULT_JSON: &str = $rawLiteral;" }, 1)
    }
    # 规范：将内联常量插入到文件头部 //! 模块文档注释与 #![...] 内部属性之后，避免破坏 Rust 语法。
    $headerMatch = [regex]::Match($rsRaw, '\A((?:[ \t]*(?://!.*|#!\[[^\r\n]*\]|//[^\r\n]*)\r?\n|[ \t]*\r?\n)+)')
    if ($headerMatch.Success) {
        $header = $headerMatch.Groups[1].Value.TrimEnd()
        $rest = $rsRaw.Substring($headerMatch.Length).TrimStart("`r", "`n")
        return "$header`r`n`r`npub const DEFAULT_JSON: &str = $rawLiteral;`r`n`r`n$rest"
    }
    return "pub const DEFAULT_JSON: &str = $rawLiteral;`r`n`r`n$rsRaw"
}

function Get-RustConstSecs([string]$content, [string]$name, [string]$fallback) {
    $m = [regex]::Match($content, "const\s+$([regex]::Escape($name))\s*:\s*Duration\s*=\s*Duration::from_secs\(([^)]+)\)")
    if ($m.Success) {
        $expr = $m.Groups[1].Value.Trim()
        if ($expr -match '^(\d+)\s*\*\s*60$') { return "$($Matches[1])m" }
        if ($expr -match '^\d+$') { return "${expr}s" }
        return $expr
    }
    return $fallback
}

# =============================================================================
# 采集项目全部事件线元数据（供总览 & 重复/冲突检测共用）
# =============================================================================
function Collect-AllProjectTimelines {
    $list = New-Object System.Collections.Generic.List[object]
    $regMap = Get-RegisteredTimelineModules
    $sceneText = if (Test-Path -LiteralPath $SceneRs) { [System.IO.File]::ReadAllText($SceneRs, [System.Text.Encoding]::UTF8) } else { "" }

    # 1. 侧边避让内置剧本
    if (Test-Path -LiteralPath $SideDodgeRegistry) {
        $regText = [System.IO.File]::ReadAllText($SideDodgeRegistry, [System.Text.Encoding]::UTF8)
        $matchesRaw = [regex]::Matches($regText, '(?ms)^\s*\("([^"]+)"\s*,\s*r(#+)"([\s\S]*?)"\2\s*\)\s*,')
        foreach ($m in $matchesRaw) {
            $sid = $m.Groups[1].Value
            $body = $m.Groups[3].Value
            $exprSet = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
            $name = $sid; $pCount = 0; $dCount = 0
            try {
                $obj = $body | ConvertFrom-Json
                if ($obj.script_name) { $name = [string]$obj.script_name }
                if ($obj.phases) { $pCount = $obj.phases.Count }
                if ($obj.dwell_pool) { $dCount = $obj.dwell_pool.Count }
                Collect-JsonExpressions $obj $exprSet
            } catch {}
            $domain = if ($sid -match 'both|sandwich') { 'side_dodge_both' } else { 'side_dodge_single' }
            $list.Add([PSCustomObject]@{
                Id         = $sid
                Name       = $name
                SourceKind = 'side_dodge'
                Domain     = $domain
                AutoRandom = $true
                Wired      = $true
                Location   = "src/modules/island/side_dodge_scripts.rs"
                Detail     = "phases=$pCount, dwell_pool=$dCount"
                Exprs      = $exprSet
            })
        }
    }

    # 2. 独立 / 自定义 Rust 事件线模块
    $customMods = Get-ChildItem -LiteralPath $IslandModuleDir -Filter "*.rs" -File |
        Where-Object { $CoreIslandFiles -notcontains $_.Name } | Sort-Object Name
    foreach ($f in $customMods) {
        $modId = [System.IO.Path]::GetFileNameWithoutExtension($f.Name)
        $srcText = [System.IO.File]::ReadAllText($f.FullName, [System.Text.Encoding]::UTF8)
        $exprSet = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
        $obj = $null; $label = $modId; $autoRand = $false; $variantCount = 0
        $mJson = [regex]::Match($srcText, '(?ms)r(#+)"(\{[\s\S]*?\})"\1')
        if ($mJson.Success) {
            try {
                $obj = $mJson.Groups[2].Value | ConvertFrom-Json
                $nm = [string](Get-MetaProp $obj @('name', 'script_name'))
                if (-not [string]::IsNullOrWhiteSpace($nm)) { $label = $nm }
                if ((Get-MetaProp $obj @('auto_random')) -eq $true -or (Get-MetaProp $obj @('category')) -eq 'random_pool') { $autoRand = $true }
                $vars = Get-MetaProp $obj @('variants')
                if ($vars -and $vars.Count -gt 0) { $variantCount = $vars.Count }
                Collect-JsonExpressions $obj $exprSet
            } catch {}
        }
        $modCat = if ($autoRand) { 'random_pool' } else { 'event_timeline' }
        $domain = Infer-TriggerDomain $modId $obj $srcText $modCat
        $isRegistered = $regMap.ContainsKey($modId)
        $isReferencedInScene = ($sceneText -match "(?:super::|crate::modules::island::)?$([regex]::Escape($modId))::")
        $wired = $isRegistered -or $isReferencedInScene
        $wireStatus = if ($isRegistered) { "已注册接管" } elseif ($isReferencedInScene) { "已在scene.rs接入" } else { "未接管" }
        $list.Add([PSCustomObject]@{
            Id           = $modId
            Name         = $label
            SourceKind   = 'custom_mod'
            Domain       = $domain
            AutoRandom   = $autoRand
            VariantCount = $variantCount
            Wired        = $wired
            WireStatus   = $wireStatus
            Location     = "src/modules/island/$($f.Name)"
            Detail       = $wireStatus
            Exprs        = $exprSet
        })
    }

    # 3. 源码内置硬编码事件线
    $builtins = @(
        @("quiet_sleep",      "静置犯困与唤醒",     "quiet_sleep",      $false, "robot_activity.rs", @("Peek","Yawn","Sleepy","Happy")),
        @("work_fatigue",     "连续工作疲劳提醒",   "work_fatigue",     $false, "robot_activity.rs", @("Stretch","Yawn","LowAlert","Sad")),
        @("focus_typing",     "专注打字陪伴",       "focus_typing",     $false, "robot_activity.rs", @("Working","Yawn","Thinking","Smug","Done")),
        @("video_watch",      "视频陪看与摸鱼",     "video_watch",      $false, "robot_activity.rs", @("Watching","Slacking")),
        @("daydream_pool",    "闲时发呆卖萌轮播",   "daydream_pool",    $true,  "robot_activity.rs", @("Wink","Daydream","Peek","Happy","Love","Shy","Smug","Cat","Ghost","Alien","Angel")),
        @("mouse_tease",      "鼠标左右快速逗弄",   "mouse_tease",      $false, "robot_activity.rs", @("Dizzy")),
        @("startup_climb",    "启动攀爬入场",       "startup_climb",    $false, "robot.rs",          @("Idle")),
        @("idle_blink",       "待机定时眨眼",       "idle_blink",       $false, "robot.rs",          @("Idle")),
        @("poke_combo",       "戳一戳四连击",       "poke_combo",       $false, "scene.rs",          @("Happy","Shy","Love","Dizzy","Angry")),
        @("music_cadence",    "音乐律动与副歌",     "music_cadence",    $true,  "state.rs",          @("Vibing","Singing","Chill","Rock","DJ","Bass","Wink","Thinking")),
        @("salary_events",    "工资里程碑与下班",   "salary_events",    $false, "state.rs",          @("Chewing","Money","Offwork")),
        @("system_events",    "系统/外设/配额事件", "system_events",    $false, "state.rs/app.rs",   @("LowAlert","Error","Charging","Sad","Notify","Thinking")),
        @("ambient_weather",  "天气与插件环境",     "ambient_weather",  $false, "state.rs",          @("Thunder","Snow","Hot","Cold","Rainy","Night","Sunny"))
    )
    foreach ($b in $builtins) {
        $set = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
        foreach ($e in $b[5]) { [void]$set.Add($e) }
        $list.Add([PSCustomObject]@{
            Id         = $b[0]
            Name       = $b[1]
            SourceKind = 'builtin_core'
            Domain     = $b[2]
            AutoRandom = $b[3]
            Wired      = $true
            Location   = $b[4]
            Detail     = "内置核心实现"
            Exprs      = $set
        })
    }
    return $list
}

function Get-JaccardSimilarity($setA, $setB) {
    if ($null -eq $setA -or $null -eq $setB -or $setA.Count -eq 0 -or $setB.Count -eq 0) { return 0.0 }
    $inter = 0
    foreach ($x in $setA) { if ($setB.Contains($x)) { $inter++ } }
    $union = $setA.Count + $setB.Count - $inter
    if ($union -eq 0) { return 0.0 }
    return [double]$inter / [double]$union
}

function Invoke-ConflictAudit([object]$candidate = $null) {
    $all = Collect-AllProjectTimelines
    $issues = 0

    if ($null -ne $candidate) {
        # 单条待导入事件线的增量冲突预检
        foreach ($ex in $all) {
            if ($ex.Id -eq $candidate.Id -and $ex.SourceKind -eq $candidate.SourceKind) { continue }

            # 1) 同名但不同来源（例如独立模块与内置核心重名）
            if ($ex.Id -eq $candidate.Id) {
                $issues++
                Write-Host ("  [冲突预警·同名] '{0}' 与已有 {1} ({2}) 同名！" -f $candidate.Id, $ex.Name, $ex.Location) -ForegroundColor Red
                Write-Host "                  若实现 IslandTimeline 且触发域一致，注册后会自动接管；否则会造成新旧两套并存。" -ForegroundColor Yellow
                continue
            }

            # 2) 异名同触发域冲突（非 side_dodge/daydream 多剧本池）
            $isMultiPool = $candidate.Domain -in @('side_dodge_single', 'side_dodge_both', 'daydream_pool')
            if (-not $isMultiPool -and -not $candidate.Domain.StartsWith('custom:') -and $ex.Domain -eq $candidate.Domain) {
                $issues++
                Write-Host ("  [冲突预警·异名同域] '{0}' 与现有 '{1}' ({2}) 监听相同触发域 [{3}]！" -f $candidate.Id, $ex.Id, $ex.Location, $candidate.Domain) -ForegroundColor Red
                Write-Host "                      即使名称不同，同时启用也会争抢表情输出，请确认是替换旧事件线还是更改触发域。" -ForegroundColor Yellow
            }

            # 3) 表情序列高度相似（>= 80%）
            if ($candidate.Exprs.Count -ge 2 -and $ex.Exprs.Count -ge 2 -and $candidate.SourceKind -eq $ex.SourceKind) {
                $sim = Get-JaccardSimilarity $candidate.Exprs $ex.Exprs
                if ($sim -ge 0.80) {
                    $issues++
                    $pct = [math]::Round($sim * 100)
                    Write-Host ("  [重复预警·内容相似 {0}%] '{1}' 与现有 '{2}' ({3}) 表情集合高度重合，疑似异名重复事件线。" -f $pct, $candidate.Id, $ex.Id, $ex.Name) -ForegroundColor Yellow
                }
            }
        }
        return $issues
    }

    # 全项目冲突与重复体检
    Write-Host ""
    Write-Host "======================================================================" -ForegroundColor Cyan
    Write-Host "  全项目事件线重复与冲突体检（同名 / 异名同域 / 内容相似 / 未接管）" -ForegroundColor Cyan
    Write-Host "======================================================================" -ForegroundColor Cyan

    # 检查 1：未接管孤儿模块
    $unwired = @($all | Where-Object { $_.SourceKind -eq 'custom_mod' -and -not $_.Wired })
    if ($unwired.Count -gt 0) {
        Write-Host ""
        Write-Host "[检查 1] 未注册 / 未接管模块：" -ForegroundColor Yellow
        foreach ($u in $unwired) {
            $issues++
            Write-Host ("  - [未接管] {0} ({1}) | 触发域: {2} | 位置: {3}" -f $u.Id, $u.Name, $u.Domain, $u.Location) -ForegroundColor Red
            Write-Host "             说明：尚未实现 IslandTimeline 注册到 TimelineRegistry，也未被 scene.rs 调用，运行时不会生效。" -ForegroundColor Gray
        }
    }

    # 检查 2：按触发域分组，发现同名或异名同域冲突（排除允许共存的多剧本随机池）
    $domainGroups = @($all | Where-Object {
        $_.Domain -notin @('side_dodge_single', 'side_dodge_both', 'daydream_pool') -and -not $_.Domain.StartsWith('custom:')
    } | Group-Object Domain | Where-Object { $_.Count -gt 1 })

    if ($domainGroups.Count -gt 0) {
        Write-Host ""
        Write-Host "[检查 2] 同名 / 异名同触发域冲突：" -ForegroundColor Yellow
        foreach ($g in $domainGroups) {
            $issues++
            $names = ($g.Group | ForEach-Object { "$($_.Id)[$($_.Location)]" }) -join "  <-->  "
            Write-Host ("  - [同域冲突] 触发域 '{0}' 存在 {1} 套事件线: {2}" -f $g.Name, $g.Count, $names) -ForegroundColor Red
            $hasWiredCustom = (@($g.Group | Where-Object { $_.SourceKind -eq 'custom_mod' -and $_.Wired })).Count -gt 0
            if ($hasWiredCustom) {
                Write-Host "               状态：自定义模块已注册接管，运行时将优先覆盖旧硬编码。" -ForegroundColor Green
            } else {
                Write-Host "               状态：新模块尚未接管，当前实际仍运行旧实现；建议实现 IslandTimeline 自动注册或清理冗余模块。" -ForegroundColor DarkYellow
            }
        }
    }

    # 检查 3：同类别下表情序列相似度 >= 80%（检测异名重复剧本）
    $simFound = $false
    for ($i = 0; $i -lt $all.Count; $i++) {
        for ($j = $i + 1; $j -lt $all.Count; $j++) {
            $a = $all[$i]; $b = $all[$j]
            if ($a.SourceKind -ne $b.SourceKind) { continue }
            if ($a.Exprs.Count -lt 2 -or $b.Exprs.Count -lt 2) { continue }
            $sim = Get-JaccardSimilarity $a.Exprs $b.Exprs
            if ($sim -ge 0.80) {
                if (-not $simFound) {
                    Write-Host ""
                    Write-Host "[检查 3] 异名内容高度相似（表情集合重合 >= 80%）：" -ForegroundColor Yellow
                    $simFound = $true
                }
                $issues++
                $pct = [math]::Round($sim * 100)
                Write-Host ("  - [疑似重复 {0}%] '{1}' ({2})  <-->  '{3}' ({4})" -f $pct, $a.Id, $a.Name, $b.Id, $b.Name) -ForegroundColor Yellow
            }
        }
    }

    Write-Host ""
    if ($issues -eq 0) {
        Write-Host "[通过] 未发现同名冲突、异名同域冲突、内容重复或未接管模块。" -ForegroundColor Green
    } else {
        Write-Host ("[汇总] 共发现 {0} 项冲突/风险提示，请按上述说明核对。" -f $issues) -ForegroundColor Yellow
    }
    Write-Host ""
    return $issues
}

function Remove-RustModBlock([string]$content, [string]$modName) {
    $pattern = "(?m)^(?:#\[allow\([^\r\n]*\)\]\r?\n)?pub mod $([regex]::Escape($modName))\s*\{"
    $match = [regex]::Match($content, $pattern)
    if (-not $match.Success) { return $content }
    $braceStart = $content.IndexOf('{', $match.Index)
    $depth = 0; $endIdx = -1
    for ($idx = $braceStart; $idx -lt $content.Length; $idx++) {
        $ch = $content[$idx]
        if ($ch -eq '{') { $depth++ }
        elseif ($ch -eq '}') { $depth--; if ($depth -eq 0) { $endIdx = $idx; break } }
    }
    if ($endIdx -le $braceStart) { return $content }
    $after = $content.Substring($endIdx + 1) -replace "^(?:\r?\n){1,2}", ""
    return $content.Substring(0, $match.Index) + $after
}

function Remove-SideDodgeScript([string]$scriptId) {
    if (-not (Test-Path -LiteralPath $SideDodgeRegistry)) { return $false }
    $reg = [System.IO.File]::ReadAllText($SideDodgeRegistry, [System.Text.Encoding]::UTF8)
    $escaped = [regex]::Escape($scriptId)
    $changed = $false

    $patternRaw = "(?ms)^[ \t]*\(`"$escaped`"\s*,\s*r(#+)""[\s\S]*?""\1\s*\)\s*,\r?\n?"
    if ([regex]::IsMatch($reg, $patternRaw)) {
        $reg = [regex]::Replace($reg, $patternRaw, "", 1)
        $changed = $true
    }
    $patternInc = "(?m)^[ \t]*\(`"$escaped`"\s*,\s*include_str!\([^\r\n]+\)\s*\)\s*,\r?\n?"
    if ([regex]::IsMatch($reg, $patternInc)) {
        $reg = [regex]::Replace($reg, $patternInc, "", 1)
        $changed = $true
    }

    $safeId = ConvertTo-SafeIdent $scriptId
    $afterMod = Remove-RustModBlock $reg $safeId
    if ($afterMod -ne $reg) {
        $reg = $afterMod
        $changed = $true
    }
    if ($changed) {
        [System.IO.File]::WriteAllText($SideDodgeRegistry, $reg, $Utf8NoBom)
    }
    return $changed
}

function Remove-CustomTimelineModule([string]$modId) {
    $safeId = ConvertTo-SafeIdent $modId
    $rsFile = Join-Path $IslandModuleDir "$safeId.rs"
    $removedAny = $false

    # 1. 从 timeline_registry.rs 移除注册行
    if (Test-Path -LiteralPath $TimelineRegistryRs) {
        $regText = [System.IO.File]::ReadAllText($TimelineRegistryRs, [System.Text.Encoding]::UTF8)
        $regPattern = "(?m)^[ \t]*registry\.register\(Box::new\(super::$([regex]::Escape($safeId))::[^\r\n]+\)\);\r?\n?"
        if ([regex]::IsMatch($regText, $regPattern)) {
            $regText = [regex]::Replace($regText, $regPattern, "")
            [System.IO.File]::WriteAllText($TimelineRegistryRs, $regText, $Utf8NoBom)
            $removedAny = $true
        }
    }

    # 2. 从 src/modules/island/mod.rs 移除 mod 声明
    if (Test-Path -LiteralPath $IslandModRs) {
        $modText = [System.IO.File]::ReadAllText($IslandModRs, [System.Text.Encoding]::UTF8)
        $modPattern = "(?m)^(?:#\[allow\(dead_code\)\]\r?\n)?[ \t]*(?:pub(?:\([^)]*\))?\s+)?mod\s+$([regex]::Escape($safeId))\s*;\r?\n?"
        if ([regex]::IsMatch($modText, $modPattern)) {
            $modText = [regex]::Replace($modText, $modPattern, "")
            $modText = $modText -replace "(\r?\n){3,}", "`r`n`r`n"
            [System.IO.File]::WriteAllText($IslandModRs, $modText, $Utf8NoBom)
            $removedAny = $true
        }
    }

    # 3. 删除 .rs 文件
    if (Test-Path -LiteralPath $rsFile) {
        Remove-Item -LiteralPath $rsFile -Force
        $removedAny = $true
    }
    return $removedAny
}

function Invoke-CleanupWizard {
    $all = Collect-AllProjectTimelines
    Write-Host ""
    Write-Host "======================================================================" -ForegroundColor Cyan
    Write-Host "  清理冗余 / 冲突事件线模块（选择保留与删除）" -ForegroundColor Cyan
    Write-Host "======================================================================" -ForegroundColor Cyan
    Write-Host "  [1] 按冲突/同域组逐组处理（选择保留哪一个，自动清理同组冗余）"
    Write-Host "  [2] 清理未接管的孤儿模块（逐个选择保留或删除）"
    Write-Host "  [3] 从全部可管理事件线（侧边剧本 + 独立模块）中手动选择删除"
    Write-Host "  [0] 返回主菜单"
    Write-Host ""
    $sub = (Read-Host "请选择清理方式 [1/2/3/0]").Trim()
    if ($sub -eq '0' -or [string]::IsNullOrWhiteSpace($sub)) { return }

    $toDelete = New-Object System.Collections.Generic.List[object]

    if ($sub -eq '1') {
        $domainGroups = @($all | Where-Object {
            $_.Domain -notin @('side_dodge_single', 'side_dodge_both', 'daydream_pool') -and -not $_.Domain.StartsWith('custom:')
        } | Group-Object Domain | Where-Object { $_.Count -gt 1 })

        if ($domainGroups.Count -eq 0) {
            Write-Host "[通过] 当前没有同域冲突组需要处理。" -ForegroundColor Green
            return
        }

        foreach ($g in $domainGroups) {
            Write-Host ""
            Write-Host ("冲突触发域: '{0}'（共 {1} 套，请选择要【保留】的一项）：" -f $g.Name, $g.Count) -ForegroundColor Yellow
            $items = @($g.Group)
            for ($i = 0; $i -lt $items.Count; $i++) {
                $it = $items[$i]
                $tag = if ($it.SourceKind -eq 'builtin_core') { "核心内置·不可删文件" } elseif ($it.Wired) { "独立模块·已接管" } else { "独立模块·未接管" }
                Write-Host ("  [{0}] {1,-18} | {2,-14} | {3} ({4})" -f ($i + 1), $it.Id, $it.Name, $tag, $it.Location)
            }
            Write-Host "  [0] 跳过本组（全部保留）"
            $keepPick = (Read-Host "请输入要保留的编号 [0-$($items.Count)]").Trim()
            if ($keepPick -match '^\d+$') {
                $k = [int]$keepPick
                if ($k -ge 1 -and $k -le $items.Count) {
                    $kept = $items[$k - 1]
                    Write-Host ("  -> 选择保留: {0} ({1})" -f $kept.Id, $kept.Location) -ForegroundColor Green
                    for ($i = 0; $i -lt $items.Count; $i++) {
                        if ($i -eq ($k - 1)) { continue }
                        $other = $items[$i]
                        if ($other.SourceKind -eq 'builtin_core') {
                            Write-Host ("  -> [提示] {0} ({1}) 为核心内置实现，若保留独立模块请确保其实现 IslandTimeline 自动接管即可覆盖旧逻辑。" -f $other.Id, $other.Location) -ForegroundColor DarkYellow
                        } else {
                            $toDelete.Add($other)
                        }
                    }
                }
            }
        }
    } elseif ($sub -eq '2') {
        $unwired = @($all | Where-Object { $_.SourceKind -eq 'custom_mod' -and -not $_.Wired })
        if ($unwired.Count -eq 0) {
            Write-Host "[通过] 当前没有未接管的孤儿模块。" -ForegroundColor Green
            return
        }
        Write-Host ""
        Write-Host "以下模块尚未接管（未注册到 TimelineRegistry 且未被 scene.rs 调用）：" -ForegroundColor Yellow
        for ($i = 0; $i -lt $unwired.Count; $i++) {
            $u = $unwired[$i]
            Write-Host ("  [{0}] {1,-18} | {2,-14} | 域:{3} | {4}" -f ($i + 1), $u.Id, $u.Name, $u.Domain, $u.Location)
        }
        Write-Host "  [A] 全部清理"
        Write-Host "  [0] 取消（全部保留）"
        $pick = (Read-Host "请输入要【删除】的编号（多个逗号分隔，或 A 全部清理，0 保留）").Trim()
        if ($pick.ToUpperInvariant() -eq 'A') {
            foreach ($u in $unwired) { $toDelete.Add($u) }
        } elseif ($pick -ne '0' -and -not [string]::IsNullOrWhiteSpace($pick)) {
            foreach ($tok in ($pick -split '[,，\s]+')) {
                if ($tok -match '^\d+$') {
                    $n = [int]$tok
                    if ($n -ge 1 -and $n -le $unwired.Count) { $toDelete.Add($unwired[$n - 1]) }
                }
            }
        }
    } elseif ($sub -eq '3') {
        $manageable = @($all | Where-Object { $_.SourceKind -in @('side_dodge', 'custom_mod') })
        if ($manageable.Count -eq 0) {
            Write-Host "[提示] 当前没有可删除的侧边剧本或独立模块。" -ForegroundColor Yellow
            return
        }
        Write-Host ""
        Write-Host "全部可管理事件线（核心内置硬编码不可直接删除，已隐藏）：" -ForegroundColor Cyan
        for ($i = 0; $i -lt $manageable.Count; $i++) {
            $m = $manageable[$i]
            $kindTxt = if ($m.SourceKind -eq 'side_dodge') { "侧边剧本" } else { "独立模块($($m.WireStatus))" }
            Write-Host ("  [{0}] {1,-18} | {2,-14} | {3}" -f ($i + 1), $m.Id, $m.Name, $kindTxt)
        }
        Write-Host "  [0] 返回（全部保留）"
        $pick = (Read-Host "请输入要【删除】的编号（多个可用逗号分隔，未选中的将全部保留）").Trim()
        if ($pick -ne '0' -and -not [string]::IsNullOrWhiteSpace($pick)) {
            foreach ($tok in ($pick -split '[,，\s]+')) {
                if ($tok -match '^\d+$') {
                    $n = [int]$tok
                    if ($n -ge 1 -and $n -le $manageable.Count) { $toDelete.Add($manageable[$n - 1]) }
                }
            }
        }
    } else {
        Write-Host "[提示] 无效选项。" -ForegroundColor Yellow
        return
    }

    if ($toDelete.Count -eq 0) {
        Write-Host "[完成] 未选择删除任何模块，已全部保留。" -ForegroundColor Cyan
        return
    }

    Write-Host ""
    Write-Host "即将清理以下 $($toDelete.Count) 个模块/剧本（同步移除 mod.rs / TimelineRegistry / BUILTIN_SCRIPTS 引用）：" -ForegroundColor Red
    foreach ($d in $toDelete) {
        Write-Host ("  - [{0}] {1} ({2}) -> {3}" -f $d.SourceKind, $d.Id, $d.Name, $d.Location) -ForegroundColor Red
    }
    $confirm = (Read-Host "确认执行清理？输入 Y 确认，其他任意键取消").Trim().ToUpperInvariant()
    if ($confirm -ne 'Y') {
        Write-Host "已取消清理，未修改任何文件。" -ForegroundColor Yellow
        return
    }

    $cleaned = 0
    foreach ($d in $toDelete) {
        $ok = if ($d.SourceKind -eq 'side_dodge') {
            Remove-SideDodgeScript $d.Id
        } else {
            Remove-CustomTimelineModule $d.Id
        }
        if ($ok) {
            Write-Host ("  [已清理] {0} ({1})" -f $d.Id, $d.Location) -ForegroundColor Green
            $cleaned++
        } else {
            Write-Host ("  [未变更] {0}" -f $d.Id) -ForegroundColor Yellow
        }
    }
    Write-Host ""
    Write-Host ("清理完成：共移除 {0} 个冗余模块/剧本。建议运行 cargo check 确认编译通过。" -f $cleaned) -ForegroundColor Cyan
}

function Show-ExistingTimelines {
    $all = Collect-AllProjectTimelines
    $wiredDomains = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    foreach ($x in ($all | Where-Object { $_.SourceKind -eq 'custom_mod' -and $_.Wired })) {
        [void]$wiredDomains.Add($x.Domain)
    }

    Write-Host ""
    Write-Host "======================================================================" -ForegroundColor Cyan
    Write-Host "  当前项目全部表情事件线总览（纯 Rust 源码内置）" -ForegroundColor Cyan
    Write-Host "======================================================================" -ForegroundColor Cyan

    Write-Host ""
    Write-Host "  [1] 侧边避让内置剧本 (src/modules/island/side_dodge_scripts.rs)" -ForegroundColor Yellow
    $dodgeItems = $all | Where-Object { $_.SourceKind -eq 'side_dodge' }
    if ($dodgeItems.Count -eq 0) { Write-Host "      (暂无)" -ForegroundColor Gray }
    foreach ($d in $dodgeItems) {
        $sideType = if ($d.Domain -eq 'side_dodge_both') { "双侧自动随机" } else { "单侧自动随机" }
        Write-Host ("      - {0,-16} | {1,-16} | {2} | {3}" -f $d.Id, $d.Name, $sideType, $d.Detail)
    }

    Write-Host ""
    Write-Host "  [2] 独立 / 自定义 Rust 事件线模块 (src/modules/island/*.rs)" -ForegroundColor Yellow
    $customItems = $all | Where-Object { $_.SourceKind -eq 'custom_mod' }
    if ($customItems.Count -eq 0) { Write-Host "      (暂无)" -ForegroundColor Gray }
    foreach ($c in $customItems) {
        $randTag = if ($c.AutoRandom) { "自动随机" } elseif ($c.VariantCount -gt 1) { "多剧本($($c.VariantCount))" } else { "确定性" }
        $color = if ($c.Wired) { "Green" } else { "Yellow" }
        Write-Host ("      - {0,-16} | {1,-14} | {2,-8} | 域:{3,-16} | [{4}]" -f $c.Id, $c.Name, $randTag, $c.Domain, $c.WireStatus) -ForegroundColor $color
    }

    $activityRs = Join-Path $IslandModuleDir "robot_activity.rs"
    Write-Host ""
    Write-Host "  [3] 陪伴活动内置时间线 (src/modules/island/robot_activity.rs)" -ForegroundColor Yellow
    if (Test-Path -LiteralPath $activityRs) {
        $actText = [System.IO.File]::ReadAllText($activityRs, [System.Text.Encoding]::UTF8)
        $tQuiet = Get-RustConstSecs $actText "QUIET" "30s"
        $tYawn = Get-RustConstSecs $actText "YAWN" "60s"
        $tSleep = Get-RustConstSecs $actText "SLEEP" "180s"
        $tReset = Get-RustConstSecs $actText "REST_RESET" "120s"
        $t20 = Get-RustConstSecs $actText "ACTIVE_20M" "20m"
        $t30 = Get-RustConstSecs $actText "ACTIVE_30M" "30m"
        $t60 = Get-RustConstSecs $actText "ACTIVE_60M" "60m"
        $t90 = Get-RustConstSecs $actText "ACTIVE_90M" "90m"
        $tRep = Get-RustConstSecs $actText "ACTIVE_REPEAT" "30m"
        $tThink = Get-RustConstSecs $actText "TYPING_THINK_INTERVAL" "90s"
        $tLate = Get-RustConstSecs $actText "LATE_NIGHT_YAWN" "25m"
        $poolMatch = [regex]::Match($actText, 'const\s+POOL\s*:\s*\[Expression;\s*(\d+)\]')
        $poolCount = if ($poolMatch.Success) { [int]$poolMatch.Groups[1].Value } else { 11 }

        $actRows = @(
            @("quiet_sleep",    "静置犯困与唤醒",   "确定性时间线", "${tQuiet} Peek -> ${tYawn} Yawn -> ${tSleep} Sleeping -> 唤醒 Happy"),
            @("work_fatigue",   "连续工作疲劳提醒", "确定性时间线", "${t20} Stretch -> ${t30} Yawn -> ${t60} LowAlert -> ${t90} Sad -> 每${tRep}交替 (静置${tReset}重置)"),
            @("focus_typing",   "专注打字陪伴",     "确定性时间线", "15s/30s Working · 深夜${tLate} Yawn · ${tThink} Thinking · 结束 Smug/Done"),
            @("video_watch",    "视频陪看与摸鱼",   "确定性时间线", "15s/45s Watching · 工作时段首次触发 Slacking"),
            @("daydream_pool",  "闲时发呆卖萌轮播", "自动随机/轮播", "18s/75s 间隔 · ${poolCount} 表情池 + 天气/摸鱼/午后深夜哈欠"),
            @("mouse_tease",    "鼠标左右快速逗弄", "交互触发",     "Playful 下 4s 内岛附近水平折返 >=3 次 -> Dizzy")
        )
        foreach ($r in $actRows) {
            $ov = if ($wiredDomains.Contains($r[0])) { " [已由注册模块接管]" } else { "" }
            Write-Host ("      - {0,-16} | {1,-12} | {2,-10} | {3}{4}" -f $r[0], $r[1], $r[2], $r[3], $ov)
        }
    }

    Write-Host ""
    Write-Host "  [4] 核心动画与系统/交互内置事件线 (robot.rs / state.rs / scene.rs / app.rs)" -ForegroundColor Yellow
    $coreRows = @(
        @("startup_climb",   "启动攀爬入场",     "入场动画",   "0~1.15s 四阶段探头/拉起/过冲/落地眨眼"),
        @("idle_blink",      "待机定时眨眼",     "周期微动画", "2.6/3.9/3.1/4.7/3.5s 循环，单次 140ms"),
        @("poke_combo",      "戳一戳四连击",     "交互时间线", "650ms 窗: Happy -> Shy -> Love -> Dizzy (晕眩再戳 Angry)"),
        @("music_cadence",   "音乐律动与副歌",   "含定时轮播", "基态 Vibing · 高能量 Singing · 每11s轮播6表情 · 6s连切3首 Thinking"),
        @("salary_events",   "工资里程碑与下班", "业务事件",   "整元 Chewing · 10/100元 Money · 进度100% Offwork · 金币雨"),
        @("system_events",   "系统/外设/配额事件","系统事件",   "低电/配额 LowAlert · 报错 Error · 充电 Charging · 断连 Sad · OTP/Toast Notify"),
        @("ambient_weather", "天气与插件环境",   "环境事件",   "Thunder/Snow/Hot/Cold/Rainy/Night/Sunny · 主题/壁纸/音量/剪贴板/拖放/全屏回归")
    )
    foreach ($r in $coreRows) {
        $ov = if ($wiredDomains.Contains($r[0])) { " [已由注册模块接管]" } else { "" }
        Write-Host ("      - {0,-16} | {1,-12} | {2,-10} | {3}{4}" -f $r[0], $r[1], $r[2], $r[3], $ov)
    }

    Write-Host ""
    Write-Host "----------------------------------------------------------------------" -ForegroundColor DarkCyan
    Write-Host ("  统计：项目内置 Rust 源码事件线 共 {0} 条（零外部 JSON 依赖）" -f $all.Count) -ForegroundColor Cyan
    Write-Host "  提示：可在主菜单选择 [5] 执行全项目重复与冲突体检。" -ForegroundColor Gray
    Write-Host ""
}

function Select-FilesFromBuildDir {
    $candidates = Get-ChildItem -LiteralPath $BuildDir -File |
        Where-Object { $_.Extension.ToLowerInvariant() -in @('.json', '.rs') } | Sort-Object Name
    $groups = New-Object System.Collections.Generic.List[object]
    $seenBase = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    foreach ($f in $candidates) {
        $base = Get-TimelineBaseName $f.FullName
        if (-not $seenBase.Add($base)) { continue }
        $tjf = Join-Path $BuildDir "$base.timeline.json"
        $jf = Join-Path $BuildDir "$base.json"
        $rf = Join-Path $BuildDir "$base.rs"
        $files = @(); $labelParts = @()
        if (Test-Path -LiteralPath $tjf) { $files += $tjf; $labelParts += "$base.timeline.json" }
        elseif (Test-Path -LiteralPath $jf) { $files += $jf; $labelParts += "$base.json" }
        if (Test-Path -LiteralPath $rf) { $files += $rf; $labelParts += "$base.rs" }
        $groups.Add([PSCustomObject]@{ Base = $base; Label = ($labelParts -join " + "); Files = $files })
    }
    if ($groups.Count -eq 0) {
        Write-Host "[提示] build\ 目录下当前没有待导入的 .json 或 .rs 文件。" -ForegroundColor Yellow
        return @()
    }
    Write-Host ""
    Write-Host "在 build\ 目录下发现以下待导入事件线文件：" -ForegroundColor Cyan
    for ($idx = 0; $idx -lt $groups.Count; $idx++) {
        Write-Host ("  [{0}] {1}" -f ($idx + 1), $groups[$idx].Label)
    }
    Write-Host "  [A] 全部选中"
    Write-Host "  [0] 返回上级"
    Write-Host ""
    $pick = (Read-Host "请输入编号（多个可用逗号分隔，如 1,2 或 A）").Trim()
    if ($pick -eq '0' -or [string]::IsNullOrWhiteSpace($pick)) { return @() }
    $selected = New-Object System.Collections.Generic.List[string]
    if ($pick.ToUpperInvariant() -eq 'A') {
        foreach ($g in $groups) { foreach ($fp in $g.Files) { $selected.Add($fp) } }
    } else {
        foreach ($tok in ($pick -split '[,，\s]+')) {
            if ($tok -match '^\d+$') {
                $n = [int]$tok
                if ($n -ge 1 -and $n -le $groups.Count) {
                    foreach ($fp in $groups[$n - 1].Files) { $selected.Add($fp) }
                }
            }
        }
    }
    return $selected.ToArray()
}

function Prompt-ManualPaths {
    Write-Host ""
    Write-Host "提示：可直接把 .json / .rs 文件或文件夹从资源管理器拖入此窗口，再按回车。" -ForegroundColor Gray
    $first = Read-Host "请输入主文件路径或文件夹路径（回车取消）"
    if ([string]::IsNullOrWhiteSpace($first)) { return @() }
    $second = Read-Host "请输入配对的另一文件路径（可选，直接回车跳过）"
    $res = @($first.Trim('"').Trim())
    if (-not [string]::IsNullOrWhiteSpace($second)) { $res += $second.Trim('"').Trim() }
    return $res
}

function Ensure-IslandModMounted([string]$safeId, [bool]$dryRun) {
    if (-not (Test-Path -LiteralPath $IslandModRs)) { return "未找到 mod.rs" }
    $modRsContent = [System.IO.File]::ReadAllText($IslandModRs, [System.Text.Encoding]::UTF8)
    if ($modRsContent -match "(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+$([regex]::Escape($safeId))\s*;") {
        return "mod.rs 已挂载"
    }
    if (-not $dryRun) {
        $modLine = "#[allow(dead_code)]`r`nmod $safeId;`r`n"
        if ($modRsContent -match "(?m)^pub use ") {
            $modRsContent = [regex]::Replace($modRsContent, "(?m)^(?=pub use )", "$modLine`r`n", 1)
        } else {
            $modRsContent = $modRsContent.TrimEnd() + "`r`n`r`n" + $modLine
        }
        [System.IO.File]::WriteAllText($IslandModRs, $modRsContent, $Utf8NoBom)
    }
    return "自动挂载到 mod.rs"
}

function Invoke-ImportPipeline([string[]]$paths, [string]$actionMode) {
    if (-not $paths -or $paths.Count -eq 0) {
        Write-Host "[提示] 未选择任何文件。" -ForegroundColor Yellow
        return 0
    }
    if (-not (Test-Path -LiteralPath $SideDodgeRegistry)) {
        Write-Host "[错误] 找不到源码注册文件: $SideDodgeRegistry" -ForegroundColor Red
        return 1
    }

    $dryRun = ($actionMode -eq 'dryrun')
    $jsonPaths = New-Object System.Collections.Generic.List[string]
    $rsPaths = New-Object System.Collections.Generic.List[string]

    foreach ($raw in $paths) {
        if ([string]::IsNullOrWhiteSpace($raw)) { continue }
        $p = $raw.Trim('"').Trim()
        if (-not (Test-Path -LiteralPath $p)) {
            Write-Host "[错误] 找不到路径: $p" -ForegroundColor Red
            return 1
        }
        $resolved = (Resolve-Path -LiteralPath $p).Path
        if (Test-Path -LiteralPath $resolved -PathType Container) {
            Get-ChildItem -LiteralPath $resolved -File | Sort-Object Name | ForEach-Object {
                $ext = $_.Extension.ToLowerInvariant()
                if ($ext -eq '.json') { $jsonPaths.Add($_.FullName) }
                elseif ($ext -eq '.rs') { $rsPaths.Add($_.FullName) }
            }
        } else {
            $ext = [System.IO.Path]::GetExtension($resolved).ToLowerInvariant()
            if ($ext -eq '.json') { $jsonPaths.Add($resolved) }
            elseif ($ext -eq '.rs') { $rsPaths.Add($resolved) }
            else { Write-Host "[警告] 忽略不支持的文件类型: $resolved" -ForegroundColor Yellow }
        }
    }

    if ($jsonPaths.Count -eq 0 -and $rsPaths.Count -eq 0) {
        Write-Host "[错误] 未找到任何 .json 或 .rs 事件线文件。" -ForegroundColor Red
        return 1
    }

    $registryContent = [System.IO.File]::ReadAllText($SideDodgeRegistry, [System.Text.Encoding]::UTF8)
    $registryDirty = $false
    $jsonMarker = "    // <AUTO_SCRIPTS_JSON_END>"
    $rsMarker = "// <AUTO_SCRIPTS_RS_END>"
    if (-not $registryContent.Contains($jsonMarker) -or -not $registryContent.Contains($rsMarker)) {
        Write-Host "[错误] $SideDodgeRegistry 缺少自动拼接标记。" -ForegroundColor Red
        return 1
    }

    $knownExprs = Get-KnownExpressions
    $overwritePolicy = switch ($actionMode) {
        'update' { 'all' }
        'dryrun' { 'preview' }
        default  { 'ask' }
    }

    $importedCount = 0; $updatedCount = 0; $skippedCount = 0; $failedCount = 0
    $consumedRs = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)

    if ($dryRun) {
        Write-Host ""
        Write-Host "[预演校验模式] 仅检查格式、重复冲突与 Rust 源码写入计划，不会修改任何文件。" -ForegroundColor Magenta
    }

    foreach ($jsonPath in $jsonPaths) {
        $jsonRaw = [System.IO.File]::ReadAllText($jsonPath, [System.Text.Encoding]::UTF8)
        try { $spec = $jsonRaw | ConvertFrom-Json } catch {
            Write-Host "[失败] JSON 语法错误 ($jsonPath): $($_.Exception.Message)" -ForegroundColor Red
            $failedCount++; continue
        }

        $baseName = Get-TimelineBaseName $jsonPath
        $matchedRs = $rsPaths | Where-Object {
            (Get-TimelineBaseName $_).Equals($baseName, [System.StringComparison]::OrdinalIgnoreCase)
        } | Select-Object -First 1
        if (-not $matchedRs -and $jsonPaths.Count -eq 1 -and $rsPaths.Count -eq 1) { $matchedRs = $rsPaths[0] }
        if ($matchedRs) { [void]$consumedRs.Add($matchedRs) }
        $rsSplicedForThisFile = $false

        $propNames = $spec.PSObject.Properties.Name
        $isBundle = ($propNames -contains 'scripts' -and $spec.scripts)
        $category = Resolve-EventCategory $spec $isBundle

        # ---- 侧边避让合集 ----
        if ($category -eq 'side_dodge' -and $isBundle) {
            foreach ($prop in $spec.scripts.PSObject.Properties) {
                $scriptId = $prop.Name.Trim()
                $entry = $prop.Value
                $entryPhases = if ($entry.timeline) { $entry.timeline } elseif ($entry.phases) { $entry.phases } else { $null }
                if ([string]::IsNullOrWhiteSpace($scriptId) -or -not $entryPhases -or $entryPhases.Count -eq 0) {
                    Write-Host "[失败] 合集剧本 '$scriptId' 缺少非空 timeline / phases。" -ForegroundColor Red
                    $failedCount++; continue
                }
                $safeId = ConvertTo-SafeIdent $scriptId
                $nameLabel = if ($entry.name) { " ($($entry.name))" } else { "" }
                $isExisting = Test-BuiltinScriptExists $registryContent $scriptId

                if ($isExisting) {
                    if ($overwritePolicy -eq 'none') { Write-Host "[跳过] '$scriptId'$nameLabel" -ForegroundColor Yellow; $skippedCount++; continue }
                    elseif ($overwritePolicy -eq 'ask') {
                        $ans = (Read-Host "事件线 '$scriptId'$nameLabel 已存在于 Rust 源码，是否覆盖更新？[Y]是 / [N]跳过 / [A]全部覆盖 / [S]全部跳过").Trim().ToUpperInvariant()
                        if ($ans -eq 'A') { $overwritePolicy = 'all' }
                        elseif ($ans -eq 'S') { $overwritePolicy = 'none'; $skippedCount++; continue }
                        elseif ($ans -ne 'Y') { Write-Host "[跳过] '$scriptId'$nameLabel" -ForegroundColor Yellow; $skippedCount++; continue }
                    }
                }

                Report-ExpressionValidation $entry 'side_dodge' $knownExprs
                $candExprs = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
                Collect-JsonExpressions $entry $candExprs
                [void](Invoke-ConflictAudit ([PSCustomObject]@{
                    Id = $scriptId; SourceKind = 'side_dodge'; Domain = (Infer-TriggerDomain $scriptId $entry "" 'side_dodge'); Exprs = $candExprs
                }))

                $singleObj = [ordered]@{
                    script_id = $scriptId; script_name = [string]$entry.name; mirror_by_side = $true
                    phases = $entryPhases; dwell_pool = if ($entry.dwell_pool) { $entry.dwell_pool } else { @() }
                    dwell_start_ms = $spec.dwell_start_ms; dwell_swap_interval_ms = $spec.dwell_swap_interval_ms
                    leave_phase = if ($spec.exit_relief) { $spec.exit_relief } else { $spec.leave_phase }
                    exit_relief_ms = $spec.exit_relief_ms
                }
                $singleJson = $singleObj | ConvertTo-Json -Depth 10
                $entryAction = ""
                if (-not $dryRun) {
                    $registryContent = Upsert-BuiltinScriptEntry $registryContent $scriptId $singleJson $jsonMarker ([ref]$entryAction)
                    $registryDirty = $true
                } else { $entryAction = if ($isExisting) { "原地更新" } else { "新增插入" } }

                $rsNote = ""
                if ($matchedRs -and -not $rsSplicedForThisFile) {
                    $modName = ConvertTo-SafeIdent ("bundle_" + $baseName + "_" + $safeId)
                    $rsRaw = [System.IO.File]::ReadAllText($matchedRs, [System.Text.Encoding]::UTF8)
                    $modAction = ""
                    if (-not $dryRun) {
                        $registryContent = Replace-OrInsertRustMod $registryContent $modName $rsRaw $rsMarker ([ref]$modAction)
                        $registryDirty = $true
                    } else { $modAction = if ($registryContent.Contains("pub mod $modName")) { "原地更新" } else { "新增插入" } }
                    $rsNote = " + pub mod $modName ($modAction)"
                    $rsSplicedForThisFile = $true
                }

                $tag = if ($isExisting) { "更新" } else { "新增" }
                Write-Host "[$tag] 侧边合集剧本 '$scriptId'$nameLabel（纯 Rust 内联）" -ForegroundColor Green
                Write-Host "  - 源码: side_dodge_scripts.rs -> BUILTIN_SCRIPTS ($entryAction)$rsNote" -ForegroundColor Gray
                if ($isExisting) { $updatedCount++ } else { $importedCount++ }
            }
            continue
        }

        # ---- 侧边避让单剧本 ----
        if ($category -eq 'side_dodge') {
            $scriptId = [string]$spec.script_id
            $phases = if ($spec.phases) { $spec.phases } else { $spec.timeline }
            if ([string]::IsNullOrWhiteSpace($scriptId) -or -not $phases -or $phases.Count -eq 0) {
                Write-Host "[失败] $jsonPath 缺少侧边单剧本必填字段 (script_id / phases)。" -ForegroundColor Red
                $failedCount++; continue
            }
            $scriptId = $scriptId.Trim()
            $safeId = ConvertTo-SafeIdent $scriptId
            $nameLabel = if ($spec.script_name) { " ($($spec.script_name))" } else { "" }
            $isExisting = Test-BuiltinScriptExists $registryContent $scriptId

            if ($isExisting) {
                if ($overwritePolicy -eq 'none') { Write-Host "[跳过] '$scriptId'$nameLabel" -ForegroundColor Yellow; $skippedCount++; continue }
                elseif ($overwritePolicy -eq 'ask') {
                    $ans = (Read-Host "事件线 '$scriptId'$nameLabel 已存在于 Rust 源码，是否覆盖更新？[Y]是 / [N]跳过 / [A]全部覆盖 / [S]全部跳过").Trim().ToUpperInvariant()
                    if ($ans -eq 'A') { $overwritePolicy = 'all' }
                    elseif ($ans -eq 'S') { $overwritePolicy = 'none'; $skippedCount++; continue }
                    elseif ($ans -ne 'Y') { Write-Host "[跳过] '$scriptId'$nameLabel" -ForegroundColor Yellow; $skippedCount++; continue }
                }
            }

            Report-ExpressionValidation $spec 'side_dodge' $knownExprs
            $candExprs = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
            Collect-JsonExpressions $spec $candExprs
            [void](Invoke-ConflictAudit ([PSCustomObject]@{
                Id = $scriptId; SourceKind = 'side_dodge'; Domain = (Infer-TriggerDomain $scriptId $spec "" 'side_dodge'); Exprs = $candExprs
            }))

            $entryAction = ""
            if (-not $dryRun) {
                $registryContent = Upsert-BuiltinScriptEntry $registryContent $scriptId $jsonRaw $jsonMarker ([ref]$entryAction)
                $registryDirty = $true
            } else { $entryAction = if ($isExisting) { "原地更新" } else { "新增插入" } }

            $rsNote = ""
            if ($matchedRs) {
                $rsRaw = [System.IO.File]::ReadAllText($matchedRs, [System.Text.Encoding]::UTF8)
                $modAction = ""
                if (-not $dryRun) {
                    $registryContent = Replace-OrInsertRustMod $registryContent $safeId $rsRaw $rsMarker ([ref]$modAction)
                    $registryDirty = $true
                } else { $modAction = if ($registryContent.Contains("pub mod $safeId")) { "原地更新" } else { "新增插入" } }
                $rsNote = " + pub mod $safeId ($modAction)"
            }

            $tag = if ($isExisting) { "更新" } else { "新增" }
            Write-Host "[$tag] 侧边单剧本 '$scriptId'$nameLabel（纯 Rust 内联）" -ForegroundColor Green
            Write-Host "  - 源码: side_dodge_scripts.rs -> BUILTIN_SCRIPTS ($entryAction)$rsNote" -ForegroundColor Gray
            if ($isExisting) { $updatedCount++ } else { $importedCount++ }
            continue
        }

        # ---- 独立事件线 / 自动随机事件线 ----
        $explicitId = [string](Get-MetaProp $spec @('id', 'script_id'))
        $rawId = if (-not [string]::IsNullOrWhiteSpace($explicitId)) { $explicitId.Trim() } else { $baseName }
        $safeId = ConvertTo-SafeIdent $rawId
        $targetRsPath = Join-Path $IslandModuleDir "$safeId.rs"
        $isExisting = Test-Path -LiteralPath $targetRsPath
        $kindLabel = if ($category -eq 'random_pool') { "自动随机事件线" } else { "独立事件线" }

        if ($isExisting) {
            if ($overwritePolicy -eq 'none') { Write-Host "[跳过] '$safeId'" -ForegroundColor Yellow; $skippedCount++; continue }
            elseif ($overwritePolicy -eq 'ask') {
                $ans = (Read-Host "$kindLabel '$safeId' 已存在于 Rust 源码，是否覆盖更新？[Y]是 / [N]跳过 / [A]全部覆盖 / [S]全部跳过").Trim().ToUpperInvariant()
                if ($ans -eq 'A') { $overwritePolicy = 'all' }
                elseif ($ans -eq 'S') { $overwritePolicy = 'none'; $skippedCount++; continue }
                elseif ($ans -ne 'Y') { Write-Host "[跳过] '$safeId'" -ForegroundColor Yellow; $skippedCount++; continue }
            }
        }

        $v1Check = Test-TimelineSpecV1 $spec $knownExprs
        if ($v1Check.IsV1 -and $v1Check.Errors.Count -gt 0) {
            Write-Host "[失败] $jsonPath 未通过 TIMELINE_SPEC v1 校验：" -ForegroundColor Red
            foreach ($err in $v1Check.Errors) {
                Write-Host "  - $err" -ForegroundColor Red
            }
            $failedCount++; continue
        }

        Report-ExpressionValidation $spec $category $knownExprs
        $rsPreviewText = if ($matchedRs) { [System.IO.File]::ReadAllText($matchedRs, [System.Text.Encoding]::UTF8) } elseif ($isExisting) { [System.IO.File]::ReadAllText($targetRsPath, [System.Text.Encoding]::UTF8) } else { "" }
        if ($matchedRs) {
            $rsErrors = Test-RustTimelineContract $rsPreviewText $spec $matchedRs
            if ($rsErrors.Count -gt 0) {
                Write-Host "[失败] $matchedRs 未通过 Rust 事件线配套契约校验：" -ForegroundColor Red
                foreach ($err in $rsErrors) {
                    Write-Host "  - $err" -ForegroundColor Red
                }
                $failedCount++; continue
            }
        }
        $candExprs = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
        Collect-JsonExpressions $spec $candExprs
        $candDomain = Infer-TriggerDomain $safeId $spec $rsPreviewText $category
        [void](Invoke-ConflictAudit ([PSCustomObject]@{
            Id = $safeId; SourceKind = 'custom_mod'; Domain = $candDomain; Exprs = $candExprs
        }))

        $finalRs = if ($matchedRs) {
            Inline-JsonIntoRustSource $rsPreviewText $jsonRaw
        } elseif ($isExisting) {
            Inline-JsonIntoRustSource $rsPreviewText $jsonRaw
        } elseif ($v1Check.IsV1) {
            Build-DeclarativeTimelineRustSource $safeId $candDomain $jsonRaw
        } else {
            $rawLiteral = Format-RustRawString ($jsonRaw.Trim())
            "//! Auto-generated Rust-inlined timeline module: $safeId`r`n`r`npub const DEFAULT_JSON: &str = $rawLiteral;`r`n"
        }

        if (-not $dryRun) { [System.IO.File]::WriteAllText($targetRsPath, $finalRs, $Utf8NoBom) }
        $mountNote = Ensure-IslandModMounted $safeId $dryRun
        $regNote = Register-IntoTimelineRegistry $safeId $finalRs $dryRun

        $varNote = ""
        $vars = Get-MetaProp $spec @('variants')
        if ($vars -and $vars.Count -gt 0) { $varNote = " · variants=$($vars.Count)" }
        $tag = if ($isExisting) { "更新" } else { "新增" }
        Write-Host "[$tag] $kindLabel '$safeId' | 触发域: $candDomain$varNote（纯 Rust 内联）" -ForegroundColor Green
        Write-Host "  - Rust: $targetRsPath ($mountNote)" -ForegroundColor Gray
        Write-Host "  - 注册: $regNote" -ForegroundColor Gray
        if ($isExisting) { $updatedCount++ } else { $importedCount++ }
    }

    # 处理纯 .rs 事件线模块
    foreach ($rsPath in $rsPaths) {
        if ($consumedRs.Contains($rsPath)) { continue }
        $baseName = [System.IO.Path]::GetFileNameWithoutExtension($rsPath)
        $safeId = ConvertTo-SafeIdent $baseName
        $targetRsPath = Join-Path $IslandModuleDir "$safeId.rs"
        $isExisting = Test-Path -LiteralPath $targetRsPath

        if ($isExisting) {
            if ($overwritePolicy -eq 'none') { Write-Host "[跳过] '$safeId'" -ForegroundColor Yellow; $skippedCount++; continue }
            elseif ($overwritePolicy -eq 'ask') {
                $ans = (Read-Host "纯 Rust 事件线模块 '$safeId' 已存在，是否覆盖更新？[Y]是 / [N]跳过 / [A]全部覆盖 / [S]全部跳过").Trim().ToUpperInvariant()
                if ($ans -eq 'A') { $overwritePolicy = 'all' }
                elseif ($ans -eq 'S') { $overwritePolicy = 'none'; $skippedCount++; continue }
                elseif ($ans -ne 'Y') { Write-Host "[跳过] '$safeId'" -ForegroundColor Yellow; $skippedCount++; continue }
            }
        }

        $rsRaw = [System.IO.File]::ReadAllText($rsPath, [System.Text.Encoding]::UTF8)
        $rsErrors = Test-RustTimelineContract $rsRaw $null $rsPath
        if ($rsErrors.Count -gt 0) {
            Write-Host "[失败] $rsPath 未通过 Rust 事件线配套契约校验：" -ForegroundColor Red
            foreach ($err in $rsErrors) {
                Write-Host "  - $err" -ForegroundColor Red
            }
            $failedCount++; continue
        }
        $candDomain = Infer-TriggerDomain $safeId $null $rsRaw 'event_timeline'
        [void](Invoke-ConflictAudit ([PSCustomObject]@{
            Id = $safeId; SourceKind = 'custom_mod'; Domain = $candDomain
            Exprs = (New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase))
        }))
        if (-not $dryRun) { [System.IO.File]::WriteAllText($targetRsPath, $rsRaw, $Utf8NoBom) }
        $mountNote = Ensure-IslandModMounted $safeId $dryRun
        $regNote = Register-IntoTimelineRegistry $safeId $rsRaw $dryRun

        $tag = if ($isExisting) { "更新" } else { "新增" }
        Write-Host "[$tag] 纯 Rust 事件线模块 '$safeId' | 触发域: $candDomain" -ForegroundColor Green
        Write-Host "  - Rust: $targetRsPath ($mountNote)" -ForegroundColor Gray
        Write-Host "  - 注册: $regNote" -ForegroundColor Gray
        if ($isExisting) { $updatedCount++ } else { $importedCount++ }
    }

    if (-not $dryRun -and $registryDirty) {
        [System.IO.File]::WriteAllText($SideDodgeRegistry, $registryContent, $Utf8NoBom)
    }

    Write-Host ""
    $prefix = if ($dryRun) { "[预演结束]" } else { "执行完成：" }
    Write-Host "$prefix 新增 $importedCount 个，更新 $updatedCount 个，跳过 $skippedCount 个，失败 $failedCount 个。" -ForegroundColor Cyan
    if (-not $dryRun -and ($importedCount -gt 0 -or $updatedCount -gt 0)) {
        Write-Host "下一步建议：运行 cargo check 校验编译，随后双击 build\build_release.bat 生成 Release 版本。" -ForegroundColor Gray
    }
    if ($failedCount -gt 0) { return 1 }
    return 0
}

# =============================================================================
# 入口分发
# =============================================================================
if ($Mode -eq 'list')  { Show-ExistingTimelines; exit 0 }
if ($Mode -eq 'check') { [void](Invoke-ConflictAudit); exit 0 }

if ($InputPaths.Count -gt 0) {
    if ([string]::IsNullOrWhiteSpace($Mode)) {
        Write-Host "============================================================" -ForegroundColor Cyan
        Write-Host "  检测到已拖入 $($InputPaths.Count) 个文件/文件夹" -ForegroundColor Cyan
        Write-Host "============================================================" -ForegroundColor Cyan
        Write-Host "  [1] 新增导入到 Rust 源码（并自动注册 + 冲突检测）"
        Write-Host "  [2] 更新已有 Rust 事件线（原地覆盖 + 自动注册）"
        Write-Host "  [3] 仅预演校验（检查规范、重复冲突与目标位置，不写盘）"
        Write-Host "  [0] 取消"
        Write-Host ""
        $choice = (Read-Host "请选择操作编号 [1/2/3/0]").Trim()
        switch ($choice) {
            '1' { $Mode = 'add' }
            '2' { $Mode = 'update' }
            '3' { $Mode = 'dryrun' }
            default { Write-Host "已取消。" -ForegroundColor Yellow; exit 0 }
        }
    }
    $code = Invoke-ImportPipeline -paths $InputPaths.ToArray() -actionMode $Mode
    exit $code
}

while ($true) {
    Write-Host ""
    Write-Host "============================================================" -ForegroundColor Cyan
    Write-Host "  AetherBar 通用表情事件线管理工具（纯 Rust 自动注册模式）" -ForegroundColor Cyan
    Write-Host "============================================================" -ForegroundColor Cyan
    Write-Host "  [1] 新增事件线到 Rust 源码（自动注册 + 冲突预检）"
    Write-Host "  [2] 更新已有 Rust 事件线（原地覆盖 + 刷新注册）"
    Write-Host "  [3] 预演校验（仅检查规范、重复冲突与注册计划，不写盘）"
    Write-Host "  [4] 查看当前项目全部 Rust 内置事件线"
    Write-Host "  [5] 检测重复与冲突事件线（同名 / 异名同域 / 内容相似 / 未接管）"
    Write-Host "  [6] 清理冗余 / 冲突模块（选择保留项，自动移除其余残留引用）"
    Write-Host "  [0] 退出"
    Write-Host ""
    Write-Host "  规范文档: docs\TIMELINE_SPEC.md / build\EMOJI_SCRIPT_IMPORT_GUIDE.md" -ForegroundColor Gray
    Write-Host ""
    $menu = (Read-Host "请输入操作编号 [0-6]").Trim()

    if ($menu -eq '0' -or [string]::IsNullOrWhiteSpace($menu)) { break }
    if ($menu -eq '4') { Show-ExistingTimelines; continue }
    if ($menu -eq '5') { [void](Invoke-ConflictAudit); continue }
    if ($menu -eq '6') { Invoke-CleanupWizard; continue }

    $selectedMode = switch ($menu) {
        '1' { 'add' }
        '2' { 'update' }
        '3' { 'dryrun' }
        default { Write-Host "[提示] 无效选项，请输入 0 ~ 6。" -ForegroundColor Yellow; "" }
    }
    if (-not $selectedMode) { continue }

    Write-Host ""
    Write-Host "请选择文件来源：" -ForegroundColor White
    Write-Host "  [1] 从 build\ 目录自动扫描并选择待导入文件"
    Write-Host "  [2] 手动输入或拖入 .json / .rs 文件或文件夹路径"
    Write-Host "  [0] 返回主菜单"
    $src = (Read-Host "请输入编号 [1/2/0]").Trim()
    $picked = @()
    if ($src -eq '1') { $picked = Select-FilesFromBuildDir }
    elseif ($src -eq '2') { $picked = Prompt-ManualPaths }
    else { continue }

    if ($picked.Count -gt 0) {
        [void](Invoke-ImportPipeline -paths $picked -actionMode $selectedMode)
    }
}

exit 0
