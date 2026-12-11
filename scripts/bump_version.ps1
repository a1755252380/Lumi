param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$RootDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
)

$ErrorActionPreference = 'Stop'

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "无效的版本号格式: '$Version'（期望 Major.Minor.Patch，例如 0.2.0）"
}

$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

# 1. 更新根 Cargo.toml 中 [package] 段落的 version
$cargoPath = Join-Path $RootDir 'Cargo.toml'
$cargoText = [System.IO.File]::ReadAllText($cargoPath, $utf8NoBom)
$packageVersionRegex = [regex]'(?ms)(^\[package\][^\S\r\n]*\r?\n(?:(?!^\[).)*?^version[ \t]*=[ \t]*")([^"\r\n]+)(")'
$match = $packageVersionRegex.Match($cargoText)
if (-not $match.Success) {
    throw "未能在 $cargoPath 中定位 [package] version 字段"
}
$updatedCargo = $packageVersionRegex.Replace(
    $cargoText,
    { param($m) $m.Groups[1].Value + $Version + $m.Groups[3].Value },
    1
)
[System.IO.File]::WriteAllText($cargoPath, $updatedCargo, $utf8NoBom)

# 2. 同步更新 Windows 清单 scripts\windows\app.manifest 中的 4 段版本号
$manifestPath = Join-Path $RootDir 'scripts\windows\app.manifest'
if (Test-Path $manifestPath) {
    $manifestText = [System.IO.File]::ReadAllText($manifestPath, $utf8NoBom)
    $updatedManifest = [regex]::Replace(
        $manifestText,
        '(assemblyIdentity\s+version=")[^"]+(")',
        { param($m) $m.Groups[1].Value + $Version + '.0' + $m.Groups[2].Value },
        1
    )
    [System.IO.File]::WriteAllText($manifestPath, $updatedManifest, $utf8NoBom)
}

# 3. 同步更新 installer\Lumi.iss 中的默认 AppVersion
$issPath = Join-Path $RootDir 'installer\Lumi.iss'
if (Test-Path $issPath) {
    $issText = [System.IO.File]::ReadAllText($issPath, $utf8NoBom)
    $updatedIss = [regex]::Replace(
        $issText,
        '(#define\s+AppVersion\s+")[^"]+(")',
        { param($m) $m.Groups[1].Value + $Version + $m.Groups[2].Value },
        1
    )
    [System.IO.File]::WriteAllText($issPath, $updatedIss, $utf8NoBom)
}
