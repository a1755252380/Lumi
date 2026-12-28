<#
.SYNOPSIS
    📦 构建并打包官方可选插件，自动提取 manifest 元数据与图标、计算 SHA-256 并生成 dist/plugins/registry.json。

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\pack_plugins.ps1
    powershell -ExecutionPolicy Bypass -File scripts\pack_plugins.ps1 -PrimaryBaseUrl "https://cdn.example.com/plugins" -FallbackBaseUrl "https://github.com/Lumi/Lumi/releases/download/v0.1.0"
    powershell -ExecutionPolicy Bypass -File scripts\pack_plugins.ps1 -DebugBuild -SkipBuild
#>
[CmdletBinding()]
param(
    [string]$PrimaryBaseUrl = "https://github.com/a1755252380/Lumi-plugins/releases/latest/download",
    [string]$FallbackBaseUrl = "https://github.com/a1755252380/Lumi-plugins/releases/latest/download",
    [string]$MinHostVersion = "0.1.0",
    [string]$OutDir = "dist/plugins",
    [switch]$ValidateOnly,
    [switch]$SkipBuild,
    [switch]$DebugBuild,
    [switch]$SalaryBundle,
    [string[]]$PluginId,
    [switch]$AutoVersion,
    [ValidateSet("Auto", "Major", "Minor", "Patch")]
    [string]$VersionBump = "Auto",
    [switch]$Interactive
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.IO.Compression.FileSystem

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RootDir
. (Join-Path $PSScriptRoot 'plugin_versions.ps1')
$SdkDir = Join-Path $RootDir 'crates/foundation/lumi-sdk'

$Plugins = @(
    @{
        Package = "plugin-salary"
        Dir = "crates/plugins/plugin-salary"
        DisplayName = "碎银几两"
        Description = "按月薪与班次实时估算今日工资，并与搭子面板联动。"
    },
    @{
        Package = "plugin-wallpaper"
        Dir = "crates/plugins/plugin-wallpaper"
        DisplayName = "光影随行"
        Description = "独立壁纸管理窗口，支持本地壁纸与 Wallpaper Engine 控制及亮度主题同步。"
    },
    @{
        Package = "plugin-notify"
        Dir = "crates/plugins/plugin-notify"
        DisplayName = "消息捕手"
        Description = "监听微信、QQ、飞书与企业微信消息通知，支持灵动岛弹窗、隐私模式旁侧小图标及最近通知直达。"
    },
    @{
        Package = "plugin-startup"
        Dir = "crates/plugins/plugin-startup"
        DisplayName = "序曲"
        Description = "Lumi（微光）开机启动顺序调度、备份恢复与全屏 3D 机甲开屏动画 Sidecar 插件"
    },
    @{
        Package = "plugin-netguard"
        Dir = "crates/plugins/plugin-netguard"
        DisplayName = "静界"
        Description = "Lumi Sidecar 插件：应用一键断网、临时放行更新与 GitHub 版本代查"
    },
    @{
        Package = "plugin-moyu-buddy"
        Dir = "crates/plugins/plugin-moyu-buddy"
        DisplayName = "摸鱼搭子"
        Description = "本地摄像头防偷窥望风与一键老板键：无痕隐身/最小化/关闭、精准静音、兜底工作软件与灵动岛小表情联动。"
    },
    @{
        Package = "plugin-tarot"
        Dir = "crates/plugins/plugin-tarot"
        DisplayName = "星语"
        Description = "星语是专为 Lumi 打造的沉浸式塔罗占卜插件。严格遵循传统物理法则：洗牌即锁死全套 78 张牌序与 50/50 正逆位，支持手动切牌、3×26 全牌展开选牌与单牌/圣三角/二选一牌阵，内置完整离线牌库并接入宿主统一 AI 调度与人格风格共享。"
    },
    @{
        Package = "plugin-snap-translate"
        Dir = "crates/plugins/plugin-snap-translate"
        DisplayName = "译影"
        Description = "面向 Lumi 的轻量独立 Sidecar 截图提字与快译插件。默认采用 Windows 原生 OCR 与免 Key 在线主力引擎（Google / Edge / MyMemory），支持按需下载 CTranslate2 (INT8) 离线模型兜底，并可手动触发宿主受管 AI 精译与回复润色，日常零 Token 消耗。"
    }
)

# 允许点名打包新插件，保持默认发布清单不变，避免意外发布开发中的插件。
foreach ($id in $PluginId) {
    if ($id -cmatch '^[a-z0-9][a-z0-9_-]{0,63}$' -and "plugin-$id" -notin $Plugins.Package) {
        $dir = "crates/plugins/plugin-$id"
        if (Test-Path -LiteralPath (Join-Path $RootDir "$dir/manifest.json")) {
            $Plugins += @{ Package = "plugin-$id"; Dir = $dir; DisplayName = $id }
        }
    }
}

function Assert-PluginAssets($Directory, $ExpectedId) {
    $manifest = Get-Content -LiteralPath (Join-Path $Directory 'manifest.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($manifest.id -cne $ExpectedId) { throw "插件 ID 与目录不匹配: $ExpectedId" }
    foreach ($field in $manifest.settings_schema) {
        if ($null -ne $field.dynamic_options -and $field.dynamic_options -isnot [bool]) {
            throw "$ExpectedId 的 dynamic_options 必须是布尔值"
        }
        if ($null -ne $field.actions -and $field.actions -isnot [array]) {
            throw "$ExpectedId 的 actions 必须是数组"
        }
        if ($null -ne $field.option_labels -and $field.option_labels -isnot [PSCustomObject]) {
            throw "$ExpectedId 的 option_labels 必须是对象"
        }
        if ($field.option_labels -or $field.dynamic_options) {
            if ($field.type -cne 'enum' -or !$field.options.Count -or $field.options.Count -gt 32) {
                throw "$ExpectedId 的 $($field.key) 需要枚举选项"
            }
            foreach ($prop in $field.option_labels.PSObject.Properties) {
                if ($prop.Name -cnotin $field.options -or $prop.Value -isnot [string] -or
                    !$prop.Value.Trim() -or [Text.Encoding]::UTF8.GetByteCount($prop.Value) -gt 128 -or $prop.Value -match '\p{Cc}') {
                    throw "$ExpectedId 的 option_labels 不合法: $($prop.Name)"
                }
            }
        }
        $seen = @{}
        foreach ($action in $field.actions) {
            if ($action.id -isnot [string] -or $action.id -cmatch '^(con|prn|aux|nul|com[0-9]|lpt[0-9])$' -or
                $action.id -cnotmatch '^[a-z0-9][a-z0-9_-]{0,63}$' -or $seen.ContainsKey($action.id) -or
                $seen.Count -ge 4 -or $action.label -isnot [string] -or !$action.label.Trim() -or
                [Text.Encoding]::UTF8.GetByteCount($action.label) -gt 64 -or $action.label -match '\p{Cc}') {
                throw "$ExpectedId 的字段动作不合法: $($field.key)"
            }
            $seen[$action.id] = $true
        }
    }
    if (!$manifest.icon.cover) { return }
    $cover = $manifest.icon.cover
    if ($cover.file -cne 'assets/cover.png' -or $cover.vector -cne 'assets/cover.svg') {
        throw "$ExpectedId 必须使用 assets/cover.png 和 assets/cover.svg"
    }
    $png = Get-Item -LiteralPath (Join-Path $Directory $cover.file)
    $svg = Get-Item -LiteralPath (Join-Path $Directory $cover.vector)
    foreach ($file in @($png.Directory, $png, $svg)) {
        if ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "$ExpectedId 的封面不允许链接" }
    }
    if ($png.Length -gt 4MB -or $svg.Length -gt 256KB) { throw "$ExpectedId 封面超过大小限制" }
    Add-Type -AssemblyName System.Drawing
    $image = [Drawing.Image]::FromFile($png.FullName)
    try {
        if ($image.RawFormat.Guid -notin @([Drawing.Imaging.ImageFormat]::Png.Guid, [Drawing.Imaging.ImageFormat]::Jpeg.Guid) -or
            $image.Width -gt 4096 -or $image.Height -gt 2304 -or $image.Width * 9 -ne $image.Height * 16) {
            throw "$ExpectedId 的封面需为 16:9 PNG，最大 4096×2304"
        }
    } finally { $image.Dispose() }
    $xml = [xml]::new()
    $xml.XmlResolver = $null
    if ((Get-PluginCoverBytes $png.FullName).Length -gt 4MB) { throw "$ExpectedId 的 PNG 超过 4 MiB" }
    $text = [IO.File]::ReadAllText($svg.FullName)
    if ($text -match '<!DOCTYPE|<script\b|<foreignObject\b|\son\w+\s*=|(?:href\s*=\s*["'']|url\()\s*(?!#)|@import') {
        throw "$ExpectedId 的 SVG 包含脚本或外部资源"
    }
    $xml.LoadXml($text)
    if ($xml.DocumentElement.LocalName -cne 'svg') { throw "$ExpectedId 的 SVG 根节点不合法" }
}

function Get-PluginCoverBytes($Path) {
    $image = [Drawing.Image]::FromFile($Path)
    try {
        if ($image.RawFormat.Guid -eq [Drawing.Imaging.ImageFormat]::Png.Guid) {
            return ,([IO.File]::ReadAllBytes($Path))
        }
        # 兼容旧包的 JPEG 源图。仅转换暂存副本，确保 ZIP 与市场索引使用同一份字节。
        $bitmap = [Drawing.Bitmap]::new($image, 1200, 675)
        $stream = [IO.MemoryStream]::new()
        try {
            $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
            return ,($stream.ToArray())
        } finally { $stream.Dispose(); $bitmap.Dispose() }
    } finally { $image.Dispose() }
}

$AllPluginIds = @($Plugins | ForEach-Object { $_.Package.Substring(7) })
if ($PluginId.Count -gt 0) {
    foreach ($pidItem in $PluginId) {
        if ($pidItem -notin $AllPluginIds) {
            throw "未知插件 ID: $pidItem（可选: $($AllPluginIds -join ', ')）"
        }
    }
}

if ($VersionBump -ne 'Auto') { $AutoVersion = $true }
$MergeRegistry = $Interactive -or $PSBoundParameters.ContainsKey('PluginId')
$LocalUrls = $Interactive -and -not $PSBoundParameters.ContainsKey('PrimaryBaseUrl')
if ($Interactive) {
    $AutoVersion = $true
    $AllChoice = [string]($Plugins.Count + 1)
    Write-Host "🧩 选择要打包的插件" -ForegroundColor Cyan
    for ($i = 0; $i -lt $Plugins.Count; $i++) {
        $p = $Plugins[$i]
        $label = if ($p.DisplayName) { $p.DisplayName } else { $p.Package }
        Write-Host ("  {0}. {1}" -f ($i + 1), $label)
    }
    Write-Host ("  {0}. 全部插件" -f $AllChoice)
    Write-Host "  0. 退出"
    do {
        $Choice = Read-Host "请输入编号"
        if ($Choice -eq '0') {
            return
        } elseif ($Choice -eq $AllChoice) {
            $PluginId = $AllPluginIds
            $valid = $true
        } elseif ($Choice -match '^\d+$' -and [int]$Choice -ge 1 -and [int]$Choice -le $Plugins.Count) {
            $PluginId = @($AllPluginIds[[int]$Choice - 1])
            $valid = $true
        } else {
            $valid = $false
            Write-Host "请输入 0 至 $AllChoice 的编号。" -ForegroundColor Yellow
        }
    } until ($valid)
}
if ($SalaryBundle) {
    $PluginId = @('salary')
}
if ($PluginId.Count -gt 0) {
    $Plugins = @($Plugins | Where-Object { $_.Package.Substring(7) -in $PluginId })
}
foreach ($plugin in $Plugins) {
    Assert-PluginAssets (Join-Path $RootDir $plugin.Dir) $plugin.Package.Substring(7)
}
if ($ValidateOnly) {
    Write-Host "插件资源与字段校验通过: $($Plugins.Count)"
    return
}
if ($AutoVersion -and $SkipBuild) {
    throw "自动更新版本后需要编译插件，不能与 -SkipBuild 一起使用。"
}

$PreviewById = @{}
if ($Interactive) {
    Write-Host ""
    Write-Host "🏷️ 选择版本更新类型（主版本.功能版本.修复版本）" -ForegroundColor Cyan
    foreach ($Plugin in $Plugins) {
        $Preview = New-PluginVersionPlan (Join-Path $RootDir $Plugin.Dir) $SdkDir
        $PreviewById[$Preview.Name] = $Preview
        $Current = $Preview.Previous
        Write-Host ""
        Write-Host "$($Preview.DisplayName)（当前 $Current）"
        Write-Host "  1. 版本更新    $Current → $($Preview.Targets.Major)"
        Write-Host "  2. 功能更新    $Current → $($Preview.Targets.Minor)"
        Write-Host "  3. 修复更新    $Current → $($Preview.Targets.Patch)"
        $AutoResult = if ($Preview.Targets.Auto -eq $Current) { "沿用 $Current" } else { "$Current → $($Preview.Targets.Auto)" }
        Write-Host "  回车. 自动更新 $AutoResult"
    }
    Write-Host ""
    Write-Host "  0. 退出"
    do {
        $Choice = Read-Host "请输入编号（回车自动）"
        switch ($Choice) {
            '0' { return }
            '1' { $VersionBump = 'Major' }
            '2' { $VersionBump = 'Minor' }
            '3' { $VersionBump = 'Patch' }
            ''  { $VersionBump = 'Auto' }
            default { Write-Host "请输入 0 至 3 的编号，或直接回车。" -ForegroundColor Yellow }
        }
    } until ($Choice -in '', '0', '1', '2', '3')
}

$VersionPlans = @()
$LockDir = Join-Path $RootDir 'target'
[IO.Directory]::CreateDirectory($LockDir) | Out-Null
$PackLock = [IO.File]::Open((Join-Path $LockDir 'package-plugins.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
$PackSucceeded = $false
try {
    if ($AutoVersion -or $SalaryBundle) {
        foreach ($Plugin in $Plugins) {
            $Plan = New-PluginVersionPlan (Join-Path $RootDir $Plugin.Dir) $SdkDir $VersionBump
            $Preview = $PreviewById[$Plan.Name]
            if ($Preview -and ($Preview.Previous -ne $Plan.Previous -or $Preview.Targets[$VersionBump] -ne $Plan.Version)) {
                throw "$($Plan.DisplayName) 的版本预览已变化，请重新打开打包脚本。"
            }
            if ($SkipBuild -and $Plan.Previous -ne $Plan.Version) {
                throw "碎银几两插件源码已更新，请去掉 --skip-build 重新编译。"
            }
            if ($AutoVersion) {
                $VersionPlans += $Plan
                foreach ($File in $Plan.Files) {
                    if ($File.Before -cne $File.After) {
                        [IO.File]::WriteAllText($File.Path, $File.After, $PluginUtf8)
                    }
                }
                if ($Plan.Version -ne $Plan.Previous) {
                    Write-Host "✨ $($Plugin.Package) 版本 $($Plan.Previous) → $($Plan.Version)" -ForegroundColor Cyan
                } else {
                    Write-Host "📌 $($Plugin.Package) 沿用版本 $($Plan.Version)"
                }
            }
        }
    }

    $ProfileDir = if ($DebugBuild) { "debug" } else { "release" }

    if (-not $SkipBuild) {
        $CargoArgs = @("build")
        if (-not $DebugBuild) {
            $CargoArgs += "--release"
        }
        foreach ($p in $Plugins) {
            $CargoArgs += @("-p", $p.Package)
        }
        Write-Host "🔨 [1/3] 正在构建 $($Plugins.Count) 个官方插件 ($ProfileDir)..." -ForegroundColor Cyan
        & cargo @CargoArgs
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build 失败，退出码: $LASTEXITCODE"
        }
    } else {
        Write-Host "⏭️ [1/3] 已指定 -SkipBuild，跳过 cargo build。" -ForegroundColor Yellow
    }

    $OutAbs = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $RootDir $OutDir }
    New-Item -ItemType Directory -Force -Path $OutAbs | Out-Null

    $PrimaryTrim = $PrimaryBaseUrl.TrimEnd("/")
    # GitHub Release 的附件是平铺的，普通静态源则保留 icons 子目录。
    $AssetBase = if ($PrimaryTrim -match '^https://github\.com/[^/]+/[^/]+/releases/(latest/download|download/[^/]+)$') {
        $PrimaryTrim
    } else { "$PrimaryTrim/icons" }
    $FallbackTrim = $FallbackBaseUrl.TrimEnd("/")
    $RegistryPath = Join-Path $OutAbs "registry.json"
    $RegistryEntries = New-Object System.Collections.Generic.List[object]
    if ($MergeRegistry -and (Test-Path -LiteralPath $RegistryPath)) {
        $SelectedIds = @($Plugins | ForEach-Object { $_.Package.Substring(7) })
        $CurrentRegistry = Get-Content -LiteralPath $RegistryPath -Raw -Encoding UTF8 | ConvertFrom-Json
        foreach ($Entry in $CurrentRegistry.plugins) {
            if ($Entry.id -notin $SelectedIds) { $RegistryEntries.Add($Entry) }
        }
    }
    foreach ($Plan in $VersionPlans) {
        $CurrentHash = Get-PluginSourceHash $Plan.PluginDir $Plan.SdkDir (
            [IO.File]::ReadAllText($Plan.Files[0].Path)
        ) ([IO.File]::ReadAllText($Plan.Files[1].Path))
        if ($CurrentHash -ne $Plan.Fingerprint) {
            throw "编译期间 $($Plan.Name) 的源码发生变化，请重新打包。"
        }
    }

    Write-Host "📦 [2/3] 正在打包插件 ZIP、提取图标资源并计算 SHA-256..." -ForegroundColor Cyan

    foreach ($p in $Plugins) {
        $PluginDir = Join-Path $RootDir $p.Dir
        $ManifestPath = Join-Path $PluginDir "manifest.json"
        if (-not (Test-Path $ManifestPath)) {
            throw "找不到清单文件: $ManifestPath"
        }

        $Manifest = Get-Content -Path $ManifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
        $Id = [string]$Manifest.id
        $Name = [string]$Manifest.name
        $Version = [string]$Manifest.version
        $Kind = [string]$Manifest.kind
        $Entry = [string]$Manifest.entry

        $ExePath = Join-Path $RootDir (Join-Path "target" (Join-Path $ProfileDir $Entry))
        if (-not (Test-Path $ExePath)) {
            throw "找不到编译产物: $ExePath"
        }

        if ($SalaryBundle) {
            $VersionCheck = Start-Process -FilePath $ExePath -ArgumentList "--check-version=$Version" -Wait -PassThru -WindowStyle Hidden
            if ($VersionCheck.ExitCode -ne 0) {
                throw "碎银几两插件可执行文件与清单版本不匹配，请重新编译 plugin-salary。"
            }
        }

        $ZipName = if ($SalaryBundle) { "salary.zip" } else { "$Id-v$Version-x86_64-pc-windows-msvc.zip" }
        $ZipPath = Join-Path $OutAbs $ZipName
        $PendingZip = Join-Path $OutAbs (".$Id-" + [guid]::NewGuid().ToString('N') + ".zip")

        $StageDir = Join-Path ([System.IO.Path]::GetTempPath()) ("lumi-pack-" + $Id + "-" + [System.Guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
        try {
            # 压缩包根目录直接包含 manifest.json、可执行文件与必要的 assets/，绝不包含 config.json
            Copy-Item -Force $ManifestPath (Join-Path $StageDir "manifest.json")
            Copy-Item -Force $ExePath (Join-Path $StageDir $Entry)

            $AssetsDir = Join-Path $PluginDir "assets"
            if (Test-Path $AssetsDir) {
                Copy-Item -Recurse -Force $AssetsDir (Join-Path $StageDir "assets")
            }

            if ($Manifest.icon.cover) {
                $coverPath = Join-Path $StageDir 'assets/cover.png'
                $coverBytes = Get-PluginCoverBytes $coverPath
                [IO.File]::WriteAllBytes($coverPath, $coverBytes)
            }
            [System.IO.Compression.ZipFile]::CreateFromDirectory(
                $StageDir,
                $PendingZip,
                [System.IO.Compression.CompressionLevel]::Optimal,
                $false
            )
            if (Test-Path -LiteralPath $ZipPath) {
                [IO.File]::Replace($PendingZip, $ZipPath, [NullString]::Value)
            } else {
                [IO.File]::Move($PendingZip, $ZipPath)
            }
        } finally {
            if (Test-Path -LiteralPath $PendingZip) {
                Remove-Item -LiteralPath $PendingZip -Force
            }
            $TempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
            $ResolvedStage = (Resolve-Path -LiteralPath $StageDir).Path
            if ($ResolvedStage.StartsWith($TempRoot, [StringComparison]::OrdinalIgnoreCase)) {
                Remove-Item -LiteralPath $ResolvedStage -Recurse -Force
            }
        }

        if ($SalaryBundle) {
            Copy-Item -LiteralPath $ManifestPath -Destination (Join-Path $OutAbs "salary.manifest.json") -Force
            Write-Host "碎银几两插件已打包至：$ZipPath" -ForegroundColor Green
            $PackSucceeded = $true
            return
        }

        $Sha256 = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
        $SizeBytes = (Get-Item -LiteralPath $ZipPath).Length
        Write-Host "  ✅ $ZipName  ($([math]::Round($SizeBytes / 1MB, 2)) MB · $Sha256)" -ForegroundColor Green

        $PrimaryUrl = if ($LocalUrls) { ([uri]$ZipPath).AbsoluteUri } else { "$PrimaryTrim/$ZipName" }
        $FallbackUrl = if ($LocalUrls) { $PrimaryUrl } else { "$FallbackTrim/$ZipName" }

        $Runtime = if ($Manifest.runtime) { [string]$Manifest.runtime } elseif ($Kind -eq "sidecar") { "Sidecar" } else { "Data" }
        $Summary = if ($Manifest.summary) { [string]$Manifest.summary } else { "" }
        $Description = if ($Manifest.description) { [string]$Manifest.description } else { [string]$p.Description }
        $Highlights = if ($Manifest.highlights) { @($Manifest.highlights | ForEach-Object { [string]$_ }) } else { @() }
        $LatestChange = if ($Manifest.latest_change) { [string]$Manifest.latest_change } else { "" }

        $IconObj = [ordered]@{
            key = if ($Manifest.icon -and $Manifest.icon.key) { [string]$Manifest.icon.key } else { "" }
            accent = if ($Manifest.icon -and $Manifest.icon.accent) { [string]$Manifest.icon.accent } else { "#8B7CF6" }
        }
        if ($Manifest.icon -and $Manifest.icon.file) {
            $IconRel = [string]$Manifest.icon.file
            $IconSrc = Join-Path $PluginDir $IconRel
            if (Test-Path -LiteralPath $IconSrc -PathType Leaf) {
                $IconsOutDir = Join-Path $OutAbs "icons"
                New-Item -ItemType Directory -Force -Path $IconsOutDir | Out-Null
                $IconExt = [IO.Path]::GetExtension($IconSrc).TrimStart('.').ToLowerInvariant()
                if (-not $IconExt) { $IconExt = "png" }
                $IconOutName = "$Id-$Version.$IconExt"
                $IconDst = Join-Path $IconsOutDir $IconOutName
                Copy-Item -LiteralPath $IconSrc -Destination $IconDst -Force
                $IconSha = (Get-FileHash -LiteralPath $IconDst -Algorithm SHA256).Hash.ToLowerInvariant()
                $IconUrl = if ($LocalUrls) { ([uri]$IconDst).AbsoluteUri } else { "$AssetBase/$IconOutName" }
                $IconObj["url"] = $IconUrl
                $IconObj["sha256"] = $IconSha
                Write-Host "    🖼️ 图标已提取：$IconOutName" -ForegroundColor DarkCyan
            } else {
                Write-Host "    ⚠️ 未找到图标文件 $IconRel，运行时将使用内置矢量图标 key='$($IconObj.key)' 兜底" -ForegroundColor Yellow
            }
        }

        # 封面与小图标分开发布。只允许约定的包内文件，避免把任意路径复制到公开目录。
        if ($Manifest.icon -and $Manifest.icon.cover) {
            $Cover = [ordered]@{}
            $IconsOutDir = Join-Path $OutAbs "icons"
            New-Item -ItemType Directory -Force -Path $IconsOutDir | Out-Null
            foreach ($KindName in "file", "vector") {
                $Ext = if ($KindName -eq "file") { "png" } else { "svg" }
                $Relative = [string]$Manifest.icon.cover.$KindName
                if ($Relative -cne "assets/cover.$Ext") {
                    throw "$Id 的 icon.cover.$KindName 必须为 assets/cover.$Ext"
                }
                $Source = Join-Path $PluginDir $Relative
                $AssetName = "$Id-$Version-cover.$Ext"
                $Destination = Join-Path $IconsOutDir $AssetName
                if ($KindName -eq 'file') {
                    [IO.File]::WriteAllBytes($Destination, $coverBytes)
                } else {
                    Copy-Item -LiteralPath $Source -Destination $Destination -Force -ErrorAction Stop
                }
                $Cover[$KindName] = [ordered]@{
                    url = if ($LocalUrls) { ([uri]$Destination).AbsoluteUri } else { "$AssetBase/$AssetName" }
                    sha256 = (Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash.ToLowerInvariant()
                }
            }
            $IconObj["cover"] = $Cover
        }

        $RegistryEntries.Add([ordered]@{
            id = $Id
            name = $Name
            version = $Version
            kind = $Kind
            runtime = $Runtime
            min_host_version = $MinHostVersion
            icon = $IconObj
            summary = $Summary
            description = $Description
            highlights = $Highlights
            latest_change = $LatestChange
            size_bytes = $SizeBytes
            download_url = $PrimaryUrl
            fallback_url = $FallbackUrl
            sha256 = $Sha256
        })
    }

    Write-Host "📝 [3/3] 正在生成 registry.json..." -ForegroundColor Cyan
    $RegistryObj = [ordered]@{
        registry_version = 1
        plugins = $RegistryEntries
    }
    $Json = $RegistryObj | ConvertTo-Json -Depth 6
    $Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($RegistryPath, $Json + "`n", $Utf8NoBom)

    Write-Host "🎉 打包完成！索引路径: $RegistryPath" -ForegroundColor Green
    $PackSucceeded = $true
} finally {
    try {
        if (-not $PackSucceeded) {
            foreach ($Plan in $VersionPlans) {
                foreach ($File in $Plan.Files) {
                    if ($File.Before -cne $File.After -and [IO.File]::ReadAllText($File.Path) -ceq $File.After) {
                        [IO.File]::WriteAllText($File.Path, $File.Before, $PluginUtf8)
                    }
                }
                if ($Plan.Version -ne $Plan.Previous) {
                    $CargoLock = Join-Path $RootDir 'Cargo.lock'
                    $LockText = [IO.File]::ReadAllText($CargoLock)
                    $Name = [regex]::Escape("plugin-$($Plan.Name)")
                    $Pattern = '(?m)(^name = "' + $Name + '"
?
version = ")' + [regex]::Escape($Plan.Version) + '(")'
                    $Restored = $LockText -creplace $Pattern, ('${1}' + $Plan.Previous + '${2}')
                    if ($Restored -cne $LockText) {
                        [IO.File]::WriteAllText($CargoLock, $Restored, $PluginUtf8)
                    }
                }
            }
        }
    } finally {
        $PackLock.Dispose()
    }
}
