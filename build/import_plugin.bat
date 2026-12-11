@echo off
chcp 65001 >nul
setlocal
set "SELF=%~f0"
set "TARGET_ZIP=%~1"
powershell -NoProfile -ExecutionPolicy Bypass -Command "$text = [IO.File]::ReadAllText($env:SELF, [Text.Encoding]::UTF8); $idx = $text.LastIndexOf('#===PS_BEGIN==='); if ($idx -lt 0) { throw '未找到脚本入口标记' }; & ([scriptblock]::Create($text.Substring($idx)))"
set "IMPORT_RESULT=%ERRORLEVEL%"
echo.
pause
exit /b %IMPORT_RESULT%

#===PS_BEGIN===
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem

$ScriptDir = Split-Path -Parent $env:SELF
$PluginsRoot = Join-Path $env:APPDATA 'Lumi\plugins'

function Resolve-DistDir {
    $candidates = @(
        (Join-Path (Split-Path -Parent $ScriptDir) 'dist\plugins'),
        (Join-Path $ScriptDir 'dist\plugins')
    )
    foreach ($dir in $candidates) {
        if (Test-Path -LiteralPath $dir) { return $dir }
    }
    return $null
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
                if ($rel -ieq 'config.json') { continue }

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

        $manifestPath = Join-Path $StageDir 'manifest.json'
        if (-not (Test-Path -LiteralPath $manifestPath)) {
            throw '压缩包根目录缺少 manifest.json（请勿多套一层文件夹）。'
        }

        $manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
        $id = [string]$manifest.id
        $name = [string]$manifest.name
        $version = [string]$manifest.version
        $entryExe = [string]$manifest.entry

        if ($id -cnotmatch '^[a-z0-9][a-z0-9_-]{0,63}$' -or $id -match '^((con|prn|aux|nul)|(com|lpt)[0-9])$') {
            throw "插件 ID 不符合规范: $id"
        }
        if ($entryExe -cne "plugin-$id.exe") {
            throw "清单 entry ($entryExe) 必须严格等于 plugin-$id.exe"
        }

        $stagedExe = Join-Path $StageDir $entryExe
        if (-not (Test-Path -LiteralPath $stagedExe)) {
            throw "压缩包根目录缺少可执行文件: $entryExe"
        }

        $destDir = Join-Path $PluginsRoot $id
        New-Item -ItemType Directory -Force -Path $destDir | Out-Null

        # 若目标插件正在运行，尝试先结束进程避免文件占用
        $procName = [IO.Path]::GetFileNameWithoutExtension($entryExe)
        $running = @(Get-Process -Name $procName -ErrorAction SilentlyContinue | Where-Object {
            try { $_.Path -and $_.Path.StartsWith($destDir, [StringComparison]::OrdinalIgnoreCase) } catch { $false }
        })
        if ($running.Count -gt 0) {
            Write-Host "检测到 $entryExe 正在运行，正在停止以便覆盖..." -ForegroundColor Yellow
            $running | Stop-Process -Force
            Start-Sleep -Milliseconds 400
        }

        try {
            Copy-Item -LiteralPath $manifestPath -Destination (Join-Path $destDir 'manifest.json') -Force
            Copy-Item -LiteralPath $stagedExe -Destination (Join-Path $destDir $entryExe) -Force
        } catch {
            throw "写入 $destDir 失败（可能插件进程被主程序重新拉起导致文件占用，请先在扩展中心点 停止 后重试）: $($_.Exception.Message)"
        }

        $stagedAssets = Join-Path $StageDir 'assets'
        $destAssets = Join-Path $destDir 'assets'
        if (Test-Path -LiteralPath $stagedAssets) {
            if (Test-Path -LiteralPath $destAssets) {
                Remove-Item -LiteralPath $destAssets -Recurse -Force
            }
            Copy-Item -LiteralPath $stagedAssets -Destination $destAssets -Recurse -Force
        }

        $configKept = Test-Path -LiteralPath (Join-Path $destDir 'config.json')
        $configNote = if ($configKept) { '（已保留原有 config.json）' } else { '' }
        Write-Host "[成功] $name ($id v$version) -> $destDir $configNote" -ForegroundColor Green
    } finally {
        if (Test-Path -LiteralPath $StageDir) {
            Remove-Item -LiteralPath $StageDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

$zipsToImport = New-Object System.Collections.Generic.List[string]

if (-not [string]::IsNullOrWhiteSpace($env:TARGET_ZIP)) {
    $zipsToImport.Add($env:TARGET_ZIP.Trim('"'))
} else {
    $distDir = Resolve-DistDir
    $found = @()
    if ($distDir) {
        $found = @(Get-ChildItem -LiteralPath $distDir -Filter '*.zip' -File | Sort-Object Name)
    }

    if ($found.Count -gt 0) {
        Write-Host "在 $distDir 找到以下插件包：" -ForegroundColor Cyan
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
        $inputPath = (Read-Host '请拖入插件 .zip 文件到窗口后回车（输入 0 退出）').Trim()
        if ($inputPath -eq '0' -or [string]::IsNullOrWhiteSpace($inputPath)) { return }
        $zipsToImport.Add($inputPath.Trim('"'))
    }
}

foreach ($zip in $zipsToImport) {
    Import-PluginZip -ZipPath $zip
}

Write-Host ''
Write-Host '导入完成。请打开 Lumi「设置中心 -> 扩展中心 -> 已安装」点击「重新扫描」或「Reload」生效。' -ForegroundColor Cyan