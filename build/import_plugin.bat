@echo off
chcp 65001 >nul
setlocal
set "SELF=%~f0"
set "TARGET_ZIP=%~1"
set "NO_PAUSE=%~2"
powershell -NoProfile -ExecutionPolicy Bypass -Command "$text = [IO.File]::ReadAllText($env:SELF, [Text.Encoding]::UTF8); $idx = $text.LastIndexOf('#===PS_BEGIN==='); if ($idx -lt 0) { throw '未找到脚本入口标记' }; & ([scriptblock]::Create($text.Substring($idx)))"
set "IMPORT_RESULT=%ERRORLEVEL%"
echo.
if /i not "%NO_PAUSE%"=="--no-pause" pause
exit /b %IMPORT_RESULT%

#===PS_BEGIN===
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem

$ScriptDir = Split-Path -Parent $env:SELF
$RepoRoot = Split-Path -Parent $ScriptDir
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$Utf8Bom = New-Object System.Text.UTF8Encoding($true)

function Assert-RepoRoot {
    if (-not (Test-Path -LiteralPath (Join-Path $RepoRoot 'Cargo.toml')) -or
        -not (Test-Path -LiteralPath (Join-Path $RepoRoot 'scripts\pack_plugins.ps1'))) {
        throw "未找到项目根目录结构（缺少 Cargo.toml 或 scripts\pack_plugins.ps1）：$RepoRoot"
    }
}

function Escape-PsString {
    param([string]$Value)
    if ($null -eq $Value) { return '' }
    return $Value.Replace('`', '``').Replace('"', '`"').Replace('$', '`$')
}

function Register-WorkspaceMember {
    param([Parameter(Mandatory)][string]$MemberPath)

    $cargoPath = Join-Path $RepoRoot 'Cargo.toml'
    $content = [IO.File]::ReadAllText($cargoPath, $Utf8NoBom)
    if ($content -match [regex]::Escape("`"$MemberPath`"")) {
        Write-Host "[跳过] Cargo.toml 已包含成员: $MemberPath" -ForegroundColor DarkGray
        return
    }

    $newline = if ($content.Contains("`r`n")) { "`r`n" } else { "`n" }
    $membersPattern = '(?ms)(^\[workspace\][^\[]*?^members\s*=\s*\[)(.*?)(\r?\n\])'
    $match = [regex]::Match($content, $membersPattern)
    if (-not $match.Success) {
        throw '无法在根 Cargo.toml 中定位 [workspace].members 数组。'
    }

    $body = $match.Groups[2].Value
    $trimmedBody = $body.TrimEnd()
    if (-not $trimmedBody.EndsWith(',')) {
        $trimmedBody = $trimmedBody + ','
    }
    $newBody = "$trimmedBody$newline    `"$MemberPath`""
    $updated = $content.Substring(0, $match.Groups[2].Index) + $newBody + $content.Substring($match.Groups[2].Index + $match.Groups[2].Length)
    [IO.File]::WriteAllText($cargoPath, $updated, $Utf8NoBom)
    Write-Host "[注册] 已添加到 Cargo.toml [workspace].members: $MemberPath" -ForegroundColor Green
}

function Register-PackScript {
    param(
        [Parameter(Mandatory)][string]$Id,
        [Parameter(Mandatory)][string]$DisplayName,
        [Parameter(Mandatory)][string]$Description
    )

    $packScript = Join-Path $RepoRoot 'scripts\pack_plugins.ps1'
    $content = [IO.File]::ReadAllText($packScript, $Utf8NoBom)
    $pkgName = "plugin-$Id"
    if ($content -match ("Package\s*=\s*`"" + [regex]::Escape($pkgName) + "`"")) {
        Write-Host "[跳过] scripts/pack_plugins.ps1 已注册: $pkgName" -ForegroundColor DarkGray
        return
    }

    $newline = if ($content.Contains("`r`n")) { "`r`n" } else { "`n" }
    $pluginsPattern = '(?ms)(^\$Plugins\s*=\s*@\()(.*?)(\r?\n\))'
    $match = [regex]::Match($content, $pluginsPattern)
    if (-not $match.Success) {
        throw '无法在 scripts/pack_plugins.ps1 中定位 $Plugins 列表。'
    }

    $body = $match.Groups[2].Value
    $trimmedBody = $body.TrimEnd()
    if (-not $trimmedBody.EndsWith(',')) {
        $trimmedBody = $trimmedBody + ','
    }

    $safeName = Escape-PsString $DisplayName
    $safeDesc = Escape-PsString $Description
    $entryBlock = @(
        "    @{",
        "        Package = `"$pkgName`"",
        "        Dir = `"crates/plugins/$pkgName`"",
        "        DisplayName = `"$safeName`"",
        "        Description = `"$safeDesc`"",
        "    }"
    ) -join $newline

    $newBody = "$trimmedBody$newline$entryBlock"
    $updated = $content.Substring(0, $match.Groups[2].Index) + $newBody + $content.Substring($match.Groups[2].Index + $match.Groups[2].Length)
    [IO.File]::WriteAllText($packScript, $updated, $Utf8Bom)
    Write-Host "[同步] 已注册到 scripts/pack_plugins.ps1（pack_plugins.bat 可直接打包）" -ForegroundColor Green
}

function Register-ReleaseWorkflow {
    param([Parameter(Mandatory)][string]$Id)

    $workflowPath = Join-Path $RepoRoot '.github\workflows\release-plugins.yml'
    if (-not (Test-Path -LiteralPath $workflowPath)) {
        return
    }

    $content = [IO.File]::ReadAllText($workflowPath, $Utf8NoBom)
    $newline = if ($content.Contains("`r`n")) { "`r`n" } else { "`n" }
    $optionsPattern = '(?ms)(^\s*options:\s*\r?\n)((?:\s*-\s*[^\r\n]+\r?\n)+)'
    $match = [regex]::Match($content, $optionsPattern)
    if (-not $match.Success) {
        Write-Host "[提示] 未能在 .github/workflows/release-plugins.yml 中定位 options 列表，跳过同步。" -ForegroundColor Yellow
        return
    }

    $block = $match.Groups[2].Value
    if ($block -match ("(?m)^\s*-\s*" + [regex]::Escape($Id) + "\s*$")) {
        Write-Host "[跳过] .github/workflows/release-plugins.yml 已包含插件选项: $Id" -ForegroundColor DarkGray
        return
    }

    $indentMatch = [regex]::Match($block, '(?m)^(\s*)-\s+')
    $indent = if ($indentMatch.Success) { $indentMatch.Groups[1].Value } else { '          ' }
    $newBlock = $block + "$indent- $Id$newline"
    $updated = $content.Substring(0, $match.Groups[2].Index) + $newBlock + $content.Substring($match.Groups[2].Index + $match.Groups[2].Length)
    [IO.File]::WriteAllText($workflowPath, $updated, $Utf8NoBom)
    Write-Host "[同步] 已注册到 .github/workflows/release-plugins.yml（GitHub 云端发版可用）" -ForegroundColor Green
}

function Register-GithubReleaseScript {
    param(
        [Parameter(Mandatory)][string]$Id,
        [Parameter(Mandatory)][string]$DisplayName
    )

    $releaseBat = Join-Path $ScriptDir 'github_release.bat'
    if (-not (Test-Path -LiteralPath $releaseBat)) {
        return
    }

    $content = [IO.File]::ReadAllText($releaseBat, $Utf8NoBom)
    if ($content -match 'function\s+Get-AllPlugins\b') {
        Write-Host "[同步] build/github_release.bat 已启用自动扫描插件，已自动识别: $Id" -ForegroundColor Green
        return
    }

    if ($content -match ("Id\s*=\s*'" + [regex]::Escape($Id) + "'")) {
        Write-Host "[跳过] build/github_release.bat 已注册: $Id" -ForegroundColor DarkGray
        return
    }

    $newline = if ($content.Contains("`r`n")) { "`r`n" } else { "`n" }
    $listPattern = '(?ms)(\$AllPlugins\s*=\s*@\()(.*?)(\r?\n\s*\))'
    $match = [regex]::Match($content, $listPattern)
    if (-not $match.Success) {
        Write-Host "[提示] 未能在 build/github_release.bat 中定位插件列表，请手动检查。" -ForegroundColor Yellow
        return
    }

    $body = $match.Groups[2].Value
    $trimmedBody = $body.TrimEnd()
    if (-not $trimmedBody.EndsWith(',')) {
        $trimmedBody = $trimmedBody + ','
    }
    $safeTitle = ($DisplayName.Replace("'", "''")) + " ($Id)"
    $entry = "        @{ Id = '$Id'; Dir = 'crates\plugins\plugin-$Id'; Title = '$safeTitle' }"
    $newBody = "$trimmedBody$newline$entry"
    $updated = $content.Substring(0, $match.Groups[2].Index) + $newBody + $content.Substring($match.Groups[2].Index + $match.Groups[2].Length)
    [IO.File]::WriteAllText($releaseBat, $updated, $Utf8NoBom)
    Write-Host "[同步] 已注册到 build/github_release.bat" -ForegroundColor Green
}

function Import-BinaryPlugin {
    param(
        [Parameter(Mandatory)][string]$StageDir,
        [Parameter(Mandatory)]$Manifest
    )

    $id = [string]$Manifest.id
    $name = [string]$Manifest.name
    $version = [string]$Manifest.version
    $entryExe = [string]$Manifest.entry
    $stagedExe = Join-Path $StageDir $entryExe
    if (-not (Test-Path -LiteralPath $stagedExe)) {
        throw "二进制插件包根目录缺少可执行文件: $entryExe"
    }

    $pluginsRoot = Join-Path $env:APPDATA 'Lumi\plugins'
    $destDir = Join-Path $pluginsRoot $id
    New-Item -ItemType Directory -Force -Path $destDir | Out-Null

    $procName = [IO.Path]::GetFileNameWithoutExtension($entryExe)
    $running = @(Get-Process -Name $procName -ErrorAction SilentlyContinue | Where-Object {
        try { $_.Path -and $_.Path.StartsWith($destDir, [StringComparison]::OrdinalIgnoreCase) } catch { $false }
    })
    if ($running.Count -gt 0) {
        Write-Host "检测到 $entryExe 正在运行，正在停止以便覆盖..." -ForegroundColor Yellow
        $running | Stop-Process -Force
        Start-Sleep -Milliseconds 400
    }

    Copy-Item -LiteralPath (Join-Path $StageDir 'manifest.json') -Destination (Join-Path $destDir 'manifest.json') -Force
    Copy-Item -LiteralPath $stagedExe -Destination (Join-Path $destDir $entryExe) -Force

    $stagedAssets = Join-Path $StageDir 'assets'
    $destAssets = Join-Path $destDir 'assets'
    if (Test-Path -LiteralPath $stagedAssets) {
        if (Test-Path -LiteralPath $destAssets) {
            Remove-Item -LiteralPath $destAssets -Recurse -Force
        }
        Copy-Item -LiteralPath $stagedAssets -Destination $destAssets -Recurse -Force
    }

    Write-Host "[成功] 已安装二进制插件 $name ($id v$version) -> $destDir" -ForegroundColor Green
}

function Import-PluginZip {
    param([Parameter(Mandatory)][string]$ZipPath)

    if (-not (Test-Path -LiteralPath $ZipPath)) {
        throw "找不到压缩包: $ZipPath"
    }
    $ZipFull = (Resolve-Path -LiteralPath $ZipPath).Path
    $StageDir = Join-Path ([IO.Path]::GetTempPath()) ('lumi-import-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

    try {
        $stagePrefix = [IO.Path]::GetFullPath($StageDir).TrimEnd('\') + '\'
        $archive = [IO.Compression.ZipFile]::OpenRead($ZipFull)
        try {
            foreach ($entry in $archive.Entries) {
                $rel = $entry.FullName -replace '/', '\'
                if ($rel -match '(^|\\)__MACOSX(\\|$)') { continue }

                $destPath = [IO.Path]::GetFullPath((Join-Path $StageDir $rel))
                if (-not $destPath.StartsWith($stagePrefix, [StringComparison]::OrdinalIgnoreCase)) {
                    throw "检测到非法压缩包路径: $($entry.FullName)"
                }

                if ([string]::IsNullOrEmpty($entry.Name)) {
                    New-Item -ItemType Directory -Force -Path $destPath | Out-Null
                } else {
                    $parent = Split-Path -Parent $destPath
                    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
                    [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $destPath, $true)
                }
            }
        } finally {
            $archive.Dispose()
        }

        # 识别源码根目录（支持平铺或单层 plugin-<id>/ 目录）
        $srcRoot = $null
        if ((Test-Path -LiteralPath (Join-Path $StageDir 'Cargo.toml')) -and
            (Test-Path -LiteralPath (Join-Path $StageDir 'manifest.json'))) {
            $srcRoot = $StageDir
        } else {
            $topDirs = @(Get-ChildItem -LiteralPath $StageDir -Directory)
            $topFiles = @(Get-ChildItem -LiteralPath $StageDir -File)
            if ($topDirs.Count -eq 1 -and $topFiles.Count -eq 0) {
                $candidate = $topDirs[0].FullName
                if ((Test-Path -LiteralPath (Join-Path $candidate 'Cargo.toml')) -and
                    (Test-Path -LiteralPath (Join-Path $candidate 'manifest.json'))) {
                    $srcRoot = $candidate
                }
            }
        }

        if (-not $srcRoot) {
            # 若为二进制发行包，兼容旧逻辑安装到 %APPDATA%\Lumi\plugins
            $binManifestPath = Join-Path $StageDir 'manifest.json'
            if (Test-Path -LiteralPath $binManifestPath) {
                $binManifest = Get-Content -LiteralPath $binManifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
                Import-BinaryPlugin -StageDir $StageDir -Manifest $binManifest
                return
            }
            throw '压缩包中未找到有效的插件源码（需包含 Cargo.toml 与 manifest.json）。'
        }

        $manifestPath = Join-Path $srcRoot 'manifest.json'
        $cargoPath = Join-Path $srcRoot 'Cargo.toml'
        $manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
        $id = [string]$manifest.id
        $name = [string]$manifest.name
        $version = [string]$manifest.version
        $entryExe = [string]$manifest.entry

        if ($id -cnotmatch '^[a-z0-9][a-z0-9_-]{0,63}$' -or $id -match '^((con|prn|aux|nul)|(com|lpt)[0-9])$') {
            throw "插件 ID 不符合规范: $id"
        }
        if ([string]::IsNullOrWhiteSpace($name)) {
            throw 'manifest.json 缺少有效的 name 字段。'
        }
        if ($entryExe -cne "plugin-$id.exe") {
            throw "清单 entry ($entryExe) 必须严格等于 plugin-$id.exe"
        }

        $cargoText = [IO.File]::ReadAllText($cargoPath, $Utf8NoBom)
        $pkgMatch = [regex]::Match($cargoText, '(?ms)^\[package\].*?^name\s*=\s*"([^"]+)"')
        if (-not $pkgMatch.Success -or $pkgMatch.Groups[1].Value -cne "plugin-$id") {
            throw "Cargo.toml 的 package.name 必须等于 plugin-$id"
        }

        # 自动修正从独立模板导出时常见的 lumi-sdk 相对路径
        $fixedCargo = [regex]::Replace(
            $cargoText,
            '(?m)^(\s*lumi-sdk\s*=\s*\{\s*path\s*=\s*")([^"]+)(")',
            {
                param($m)
                if ($m.Groups[2].Value -cne '../../foundation/lumi-sdk') {
                    return $m.Groups[1].Value + '../../foundation/lumi-sdk' + $m.Groups[3].Value
                }
                return $m.Value
            }
        )
        if ($fixedCargo -cne $cargoText) {
            [IO.File]::WriteAllText($cargoPath, $fixedCargo, $Utf8NoBom)
            Write-Host '[修正] 已将 Cargo.toml 中的 lumi-sdk 路径修正为 ../../foundation/lumi-sdk' -ForegroundColor Yellow
            $cargoText = $fixedCargo
        }

        $desc = [string]$manifest.description
        if ([string]::IsNullOrWhiteSpace($desc)) {
            $descMatch = [regex]::Match($cargoText, '(?ms)^\[package\].*?^description\s*=\s*"([^"]*)"')
            if ($descMatch.Success) {
                $desc = $descMatch.Groups[1].Value
            }
        }
        if ([string]::IsNullOrWhiteSpace($desc)) {
            $desc = $name
        }

        $targetRel = "crates/plugins/plugin-$id"
        $targetDir = Join-Path $RepoRoot ($targetRel -replace '/', '\')
        $stagedTarget = Join-Path $srcRoot 'target'
        if (Test-Path -LiteralPath $stagedTarget) {
            Remove-Item -LiteralPath $stagedTarget -Recurse -Force
        }

        if (Test-Path -LiteralPath $targetDir) {
            Write-Host "[更新] 目标目录已存在，正在同步替换: $targetRel" -ForegroundColor Yellow
            Remove-Item -LiteralPath $targetDir -Recurse -Force
        }
        New-Item -ItemType Directory -Force -Path $targetDir | Out-Null
        Copy-Item -Path (Join-Path $srcRoot '*') -Destination $targetDir -Recurse -Force
        Write-Host "[解压] $name (plugin-$id v$version) -> $targetRel" -ForegroundColor Green

        Register-WorkspaceMember -MemberPath $targetRel
        Register-PackScript -Id $id -DisplayName $name -Description $desc
        Register-ReleaseWorkflow -Id $id
        Register-GithubReleaseScript -Id $id -DisplayName $name

        Write-Host ''
        Write-Host "[完成] 插件 plugin-$id 已导入并完成项目注册。" -ForegroundColor Cyan
        Write-Host "  - 校验编译: cargo check -p plugin-$id"
        Write-Host '  - 本地打包: 运行 build\pack_plugins.bat'
        Write-Host '  - 云端发版: 运行 build\github_release.bat'
    } finally {
        if (Test-Path -LiteralPath $StageDir) {
            Remove-Item -LiteralPath $StageDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

Assert-RepoRoot
$zipsToImport = New-Object System.Collections.Generic.List[string]

if (-not [string]::IsNullOrWhiteSpace($env:TARGET_ZIP)) {
    $zipsToImport.Add($env:TARGET_ZIP.Trim('"'))
} else {
    $found = @(Get-ChildItem -LiteralPath $ScriptDir -Filter '*.zip' -File | Sort-Object Name)
    if ($found.Count -gt 0) {
        Write-Host "在 $ScriptDir 找到以下插件源码包：" -ForegroundColor Cyan
        for ($i = 0; $i -lt $found.Count; $i++) {
            Write-Host ("  {0}. {1}" -f ($i + 1), $found[$i].Name)
        }
        Write-Host '  A. 全部导入'
        Write-Host '  0. 退出'
        $choice = (Read-Host '请输入编号（或直接拖入任意 .zip 路径后回车）').Trim()
        if ($choice -eq '0' -or [string]::IsNullOrWhiteSpace($choice)) { return }
        if ($choice -ieq 'A') {
            foreach ($f in $found) { $zipsToImport.Add($f.FullName) }
        } elseif ($choice -match '^\d+$' -and [int]$choice -ge 1 -and [int]$choice -le $found.Count) {
            $zipsToImport.Add($found[[int]$choice - 1].FullName)
        } else {
            $zipsToImport.Add($choice.Trim('"'))
        }
    } else {
        $inputPath = (Read-Host '请拖入插件源码 .zip 文件到窗口后回车（输入 0 退出）').Trim()
        if ($inputPath -eq '0' -or [string]::IsNullOrWhiteSpace($inputPath)) { return }
        $zipsToImport.Add($inputPath.Trim('"'))
    }
}

foreach ($zip in $zipsToImport) {
    Import-PluginZip -ZipPath $zip
}
