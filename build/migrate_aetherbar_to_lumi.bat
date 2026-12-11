@echo off
chcp 65001 >nul
setlocal
set "SELF=%~f0"
powershell -NoProfile -ExecutionPolicy Bypass -Command "$text = [IO.File]::ReadAllText($env:SELF, [Text.Encoding]::UTF8); $idx = $text.LastIndexOf('#===PS_BEGIN==='); if ($idx -lt 0) { throw '未找到脚本入口标记' }; & ([scriptblock]::Create($text.Substring($idx)))"
set "MIGRATE_RESULT=%ERRORLEVEL%"
echo.
pause
exit /b %MIGRATE_RESULT%

#===PS_BEGIN===
$ErrorActionPreference = 'Stop'

Write-Host '================================================' -ForegroundColor Cyan
Write-Host '  AetherBar -> Lumi (微光) 本机数据无损迁移工具' -ForegroundColor Cyan
Write-Host '================================================' -ForegroundColor Cyan
Write-Host '说明：本脚本默认仅「复制」旧数据到 Lumi，不会删除原 AetherBar 备份。' -ForegroundColor Gray
Write-Host '      确认 Lumi 运行正常后，可随时手动清理旧目录与旧凭据。' -ForegroundColor Gray
Write-Host ''

# ------------------------------------------------------------
# [1/4] 停止运行中的旧版/新版进程
# ------------------------------------------------------------
Write-Host '[1/4] 检查并停止运行中的进程...' -ForegroundColor Yellow
foreach ($procName in @('aetherbar', 'lumi')) {
    $procs = @(Get-Process -Name $procName -ErrorAction SilentlyContinue)
    if ($procs.Count -gt 0) {
        Write-Host "  正在停止 $procName.exe ($($procs.Count) 个进程)..."
        $procs | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 500
    }
}
Write-Host '  完成。' -ForegroundColor Green
Write-Host ''

# ------------------------------------------------------------
# [2/4] 迁移 Windows 凭据管理器 (AetherBar:* -> Lumi:*)
# ------------------------------------------------------------
Write-Host '[2/4] 迁移 Windows 凭据管理器中的密钥与登录令牌...' -ForegroundColor Yellow

$credHelperCode = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class LumiCredMigrator {
    private const uint CRED_TYPE_GENERIC = 1;

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct CREDENTIAL {
        public uint Flags;
        public uint Type;
        public string TargetName;
        public string Comment;
        public System.Runtime.InteropServices.ComTypes.FILETIME LastWritten;
        public uint CredentialBlobSize;
        public IntPtr CredentialBlob;
        public uint Persist;
        public uint AttributeCount;
        public IntPtr Attributes;
        public string TargetAlias;
        public string UserName;
    }

    [DllImport("advapi32.dll", EntryPoint = "CredEnumerateW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CredEnumerate(string filter, uint flags, out uint count, out IntPtr pCredentials);

    [DllImport("advapi32.dll", EntryPoint = "CredWriteW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CredWrite(ref CREDENTIAL userCredential, uint flags);

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern void CredFree(IntPtr buffer);

    public static List<string> MigratePrefix(string oldPrefix, string newPrefix) {
        var migrated = new List<string>();
        uint count;
        IntPtr pCreds;
        if (!CredEnumerate(oldPrefix + "*", 0, out count, out pCreds)) {
            int err = Marshal.GetLastWin32Error();
            // ERROR_NOT_FOUND (1168) 表示没有旧凭据
            if (err == 1168) return migrated;
            throw new System.ComponentModel.Win32Exception(err, "CredEnumerateW failed");
        }
        try {
            int ptrSize = IntPtr.Size;
            for (int i = 0; i < count; i++) {
                IntPtr pCred = Marshal.ReadIntPtr(pCreds, i * ptrSize);
                CREDENTIAL cred = (CREDENTIAL)Marshal.PtrToStructure(pCred, typeof(CREDENTIAL));
                if (cred.Type != CRED_TYPE_GENERIC || string.IsNullOrEmpty(cred.TargetName)) continue;
                if (!cred.TargetName.StartsWith(oldPrefix, StringComparison.Ordinal)) continue;

                string newTarget = newPrefix + cred.TargetName.Substring(oldPrefix.Length);
                CREDENTIAL copy = new CREDENTIAL {
                    Flags = cred.Flags,
                    Type = cred.Type,
                    TargetName = newTarget,
                    Comment = cred.Comment,
                    CredentialBlobSize = cred.CredentialBlobSize,
                    CredentialBlob = cred.CredentialBlob,
                    Persist = cred.Persist,
                    AttributeCount = 0,
                    Attributes = IntPtr.Zero,
                    TargetAlias = cred.TargetAlias,
                    UserName = cred.UserName
                };
                if (!CredWrite(ref copy, 0)) {
                    int err = Marshal.GetLastWin32Error();
                    throw new System.ComponentModel.Win32Exception(err, "CredWriteW failed for " + newTarget);
                }
                migrated.Add(cred.TargetName + " -> " + newTarget);
            }
        } finally {
            CredFree(pCreds);
        }
        return migrated;
    }
}
'@

Add-Type -TypeDefinition $credHelperCode -Language CSharp
$migratedCreds = [LumiCredMigrator]::MigratePrefix('AetherBar:', 'Lumi:')
if ($migratedCreds.Count -eq 0) {
    Write-Host '  未发现 AetherBar:* 凭据，已跳过。' -ForegroundColor Gray
} else {
    foreach ($item in $migratedCreds) {
        Write-Host "  [已迁移] $item" -ForegroundColor Green
    }
    Write-Host "  共无损迁移 $($migratedCreds.Count) 条凭据（含分片密钥）。" -ForegroundColor Green
}
Write-Host ''

# ------------------------------------------------------------
# [3/4] 迁移 %APPDATA%\AetherBar -> %APPDATA%\Lumi
# ------------------------------------------------------------
Write-Host '[3/4] 迁移 Roaming AppData 插件与数据目录...' -ForegroundColor Yellow
$oldAppData = Join-Path $env:APPDATA 'AetherBar'
$newAppData = Join-Path $env:APPDATA 'Lumi'

if (Test-Path -LiteralPath $oldAppData) {
    New-Item -ItemType Directory -Force -Path $newAppData | Out-Null
    Copy-Item -Path (Join-Path $oldAppData '*') -Destination $newAppData -Recurse -Force
    Write-Host "  [已复制] $oldAppData -> $newAppData" -ForegroundColor Green
} else {
    Write-Host "  未找到 $oldAppData，已跳过。" -ForegroundColor Gray
}
Write-Host ''

# ------------------------------------------------------------
# [4/4] 检测安装目录 config 并清理旧版开机自启注册表键
# ------------------------------------------------------------
Write-Host '[4/4] 检查安装目录配置与开机自启注册表项...' -ForegroundColor Yellow

# 清理旧的 AetherBar 开机自启项（保留 Lumi 项，不存在则忽略）
$runKeyPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
try {
    $existingOldRun = Get-ItemProperty -Path $runKeyPath -Name 'AetherBar' -ErrorAction SilentlyContinue
    if ($null -ne $existingOldRun) {
        Remove-ItemProperty -Path $runKeyPath -Name 'AetherBar' -Force
        Write-Host '  [已清理] 旧版开机自启项 HKCU\...\Run\AetherBar' -ForegroundColor Green
    } else {
        Write-Host '  未发现旧版开机自启项。' -ForegroundColor Gray
    }
} catch {
    Write-Host "  [提示] 清理旧自启项时出现非致命错误：$($_.Exception.Message)" -ForegroundColor DarkYellow
}

# 检测旧版 Inno Setup 安装目录
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{8F9B3C4E-6A12-4D58-9C71-3E2A6B8F4A01}_is1'
$detectedInstallDir = $null
if (Test-Path -LiteralPath $uninstallKey) {
    $props = Get-ItemProperty -Path $uninstallKey -ErrorAction SilentlyContinue
    if ($props -and $props.InstallLocation) {
        $detectedInstallDir = $props.InstallLocation.TrimEnd('\')
    }
}
if (-not $detectedInstallDir) {
    foreach ($cand in @(
        (Join-Path $env:LOCALAPPDATA 'Programs\AetherBar'),
        'D:\AetherBar'
    )) {
        if (Test-Path -LiteralPath (Join-Path $cand 'config')) {
            $detectedInstallDir = $cand
            break
        }
    }
}

if ($detectedInstallDir -and (Test-Path -LiteralPath (Join-Path $detectedInstallDir 'config'))) {
    $oldConfigDir = Join-Path $detectedInstallDir 'config'
    Write-Host "  检测到旧版安装配置目录：$oldConfigDir" -ForegroundColor Cyan
    Write-Host '  提示：若使用 Lumi-Setup 安装包直接覆盖升级，安装器会自动沿用原目录的 config，无需手动复制。' -ForegroundColor Gray
    Write-Host '  若你打算把 Lumi 安装到全新目录，可输入新的 Lumi 目录路径以复制 config（直接回车跳过）：' -ForegroundColor Gray
    $targetLumiDir = (Read-Host '  新 Lumi 安装目录（回车跳过）').Trim().Trim('"')
    if (-not [string]::IsNullOrWhiteSpace($targetLumiDir)) {
        $targetConfigDir = Join-Path $targetLumiDir 'config'
        New-Item -ItemType Directory -Force -Path $targetConfigDir | Out-Null
        Copy-Item -Path (Join-Path $oldConfigDir '*') -Destination $targetConfigDir -Recurse -Force
        Write-Host "  [已复制] $oldConfigDir -> $targetConfigDir" -ForegroundColor Green
    } else {
        Write-Host '  已跳过安装目录 config 复制。' -ForegroundColor Gray
    }
} else {
    Write-Host '  未检测到独立的旧版安装包 config 目录（如使用源码目录运行，config 已自动沿用）。' -ForegroundColor Gray
}

Write-Host ''
Write-Host '================================================' -ForegroundColor Green
Write-Host '  迁移完成！现在可以编译并启动 Lumi (微光) 了。' -ForegroundColor Green
Write-Host '================================================' -ForegroundColor Green
