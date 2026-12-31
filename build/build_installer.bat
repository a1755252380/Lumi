@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion

:: 切换到脚本所在目录的上一级（项目根目录）
cd /d "%~dp0.." || exit /b 1
set "ROOT_DIR=%CD%"

echo ============================================
echo   Lumi (微光) 一键打包安装程序脚本（方案 A）
echo ============================================
echo 当前项目根目录: %ROOT_DIR%
echo.

set "SKIP_BUILD=0"
set "PROFILE=release"
set "BUILD_ARGS=--release"
set "ISCC_MODE="
set "SUFFIX="
for %%A in (%*) do (
    if /I "%%~A"=="--skip-build" (
        set "SKIP_BUILD=1"
    ) else if /I "%%~A"=="--fast" (
        set "PROFILE=release-fast"
        set "BUILD_ARGS=--profile release-fast"
        set "ISCC_MODE=/DFastTest=1"
        set "SUFFIX=-test"
    ) else (
        echo [错误] 仅支持 --fast 和 --skip-build
        exit /b 1
    )
)
set "ARTIFACTS=%ROOT_DIR%\target\!PROFILE!"

:: 1. 读取 Cargo.toml 中的版本号
set "APP_VERSION=0.1.0"
for /f "tokens=1,* delims==" %%A in ('findstr /R /C:"^version[ ]*=" Cargo.toml') do (
    set "RAW_VER=%%B"
    set "RAW_VER=!RAW_VER: =!"
    set "RAW_VER=!RAW_VER:"=!"
    if not "!RAW_VER!"=="" (
        set "APP_VERSION=!RAW_VER!"
        goto :version_done
    )
)
:version_done
echo [信息] 当前版本: %APP_VERSION%

if defined ISCC_MODE goto keep_version
if "!SKIP_BUILD!"=="1" goto keep_version
:: 1.5 交互式选择版本号更新（Major.Minor.Patch）
for /f "tokens=1,2,3 delims=." %%A in ("%APP_VERSION%") do (
    set "VER_MAJOR=%%A"
    set "VER_MINOR=%%B"
    set "VER_PATCH=%%C"
)
if not defined VER_MAJOR set "VER_MAJOR=0"
if not defined VER_MINOR set "VER_MINOR=0"
if not defined VER_PATCH set "VER_PATCH=0"

set /a "NEXT_MAJOR=VER_MAJOR + 1"
set /a "NEXT_MINOR=VER_MINOR + 1"
set /a "NEXT_PATCH=VER_PATCH + 1"

set "VER_OPT_1=!NEXT_MAJOR!.0.0"
set "VER_OPT_2=!VER_MAJOR!.!NEXT_MINOR!.0"
set "VER_OPT_3=!VER_MAJOR!.!VER_MINOR!.!NEXT_PATCH!"

echo.
echo 请选择版本号更新类型：
echo   [1] 版本更新  (!APP_VERSION! -^> !VER_OPT_1!)
echo   [2] 功能更新  (!APP_VERSION! -^> !VER_OPT_2!)
echo   [3] 修复更新  (!APP_VERSION! -^> !VER_OPT_3!)
echo   [0] 不更新    (保持 !APP_VERSION!)
echo.
choice /C 1230 /N /M "请输入选项 [1/2/3/0]: "
set "VER_CHOICE=!errorlevel!"
set "NEW_VERSION=%APP_VERSION%"
if "!VER_CHOICE!"=="1" set "NEW_VERSION=!VER_OPT_1!"
if "!VER_CHOICE!"=="2" set "NEW_VERSION=!VER_OPT_2!"
if "!VER_CHOICE!"=="3" set "NEW_VERSION=!VER_OPT_3!"

if not "!NEW_VERSION!"=="%APP_VERSION%" (
    echo [信息] 正在将版本号更新为 !NEW_VERSION! ...
    powershell -NoProfile -ExecutionPolicy Bypass -File "%ROOT_DIR%\scripts\bump_version.ps1" -Version "!NEW_VERSION!" -RootDir "%ROOT_DIR%"
    if !errorlevel! neq 0 (
        echo [错误] 更新版本号失败，请检查 Cargo.toml 或相关文件权限。
        pause
        exit /b 1
    )
    set "APP_VERSION=!NEW_VERSION!"
    echo [完成] 版本号已更新为: !APP_VERSION!
) else (
    echo [信息] 保持当前版本: %APP_VERSION%
)
echo.

:keep_version
echo 构建目录：!ARTIFACTS!
:: 2. 检测并关闭正在运行的 lumi.exe / lumi-settings.exe / 旧版 aetherbar.exe，避免编译或打包时文件被占用
set "STOPPED_ANY=0"
for %%P in (lumi.exe lumi-settings.exe aetherbar.exe) do (
    tasklist /FI "IMAGENAME eq %%P" 2>nul | find /I "%%P" >nul
    if !errorlevel! equ 0 (
        set "STOPPED_ANY=1"
        echo [1/4] 检测到 %%P 正在运行，正在停止...
        taskkill /IM %%P /F >nul 2>&1
        if !errorlevel! neq 0 (
            echo [错误] 无法停止 %%P，请手动退出后重试。
            pause
            exit /b 1
        )
        timeout /t 1 /nobreak >nul
        echo [完成] 已停止旧进程 %%P。
    )
)
if "!STOPPED_ANY!"=="0" (
    echo [1/4] 未检测到运行中的 lumi.exe。
)
echo.

:: 3. 编译 Release 产物（编译前清理 target\debug，保留 target\release）
if "%SKIP_BUILD%"=="1" (
    echo [2/4] 已指定 --skip-build，跳过 cargo 编译步骤。
) else (
    echo [计时] 开始清理 !time!
    if exist "%ROOT_DIR%\target\debug" (
        echo [2/4] 正在清理 target\debug 缓存...
        rd /s /q "%ROOT_DIR%\target\debug" 2>nul
        if exist "%ROOT_DIR%\target\debug" (
            echo [警告] target\debug 部分文件可能正被占用，未能完全删除，将继续编译。
        ) else (
            echo [完成] 已清理 target\debug。
        )
    )
    echo [2/4] 正在编译 !PROFILE! 主程序、设置中心与任务栏组件...
    echo.
    echo [计时] 开始编译 !time!
    cargo build !BUILD_ARGS! --timings -p lumi -p lumi-settings -p lumi-taskbar-tap
    if !errorlevel! neq 0 (
        echo.
        echo [失败] Release 编译出错，请检查上方错误信息。
        pause
        exit /b 1
    )
    echo [计时] 完成编译 !time!
)

if not exist "!ARTIFACTS!\lumi.exe" (
    echo [错误] 未找到编译产物: !ARTIFACTS!\lumi.exe
    pause
    exit /b 1
)
if not exist "!ARTIFACTS!\lumi-settings.exe" (
    echo [错误] 未找到编译产物: !ARTIFACTS!\lumi-settings.exe
    pause
    exit /b 1
)
if not exist "!ARTIFACTS!\lumi_taskbar_tap.dll" (
    echo [错误] 未找到编译产物: !ARTIFACTS!\lumi_taskbar_tap.dll
    pause
    exit /b 1
)
echo.

:: 跳过编译时也检查版本，避免把上个版本的程序装进新版本安装包。
powershell -NoProfile -Command "$ErrorActionPreference='Stop'; foreach ($name in 'lumi.exe','lumi-settings.exe') { $v=(Get-Item -LiteralPath (Join-Path $env:ARTIFACTS $name)).VersionInfo.ProductVersion; if ($v -ne $env:APP_VERSION) { throw ($name+' version '+$v+' != '+$env:APP_VERSION) } }"
if errorlevel 1 (
    echo [错误] 请重新编译对应模式的产物后再打包。
    pause
    exit /b 1
)
:: 4. 查找 Inno Setup 编译器 (ISCC.exe)
echo [3/4] 正在查找 Inno Setup 编译器 (ISCC.exe)...
call :find_iscc
if defined ISCC goto :iscc_found

echo.
echo [提示] 未检测到 Inno Setup，请先安装 Inno Setup（6 或 7）后再重新运行本脚本。
echo.
echo   方式 1（推荐，终端一键安装）:
echo       winget install JRSoftware.InnoSetup
echo.
echo   方式 2（官网下载）:
echo       https://jrsoftware.org/isdl.php
echo.
choice /C YN /M "是否立即尝试通过 winget 自动安装 Inno Setup"
if !errorlevel! equ 1 (
    winget install JRSoftware.InnoSetup --accept-source-agreements --accept-package-agreements
    call :find_iscc
)
if not defined ISCC (
    echo [中止] 请安装 Inno Setup 后重新双击运行 build_installer.bat。
    pause
    exit /b 1
)

:iscc_found
echo [完成] 使用编译器: %ISCC%
echo.

:: 检测是否存在简体中文语言文件
set "ISCC_EXTRA="
for %%D in ("%ISCC%") do set "ISCC_DIR=%%~dpD"
if exist "%ISCC_DIR%Languages\ChineseSimplified.isl" (
    set "ISCC_EXTRA=/DHasChineseIsl=1"
)

:: 5. 调用 ISCC 生成单文件安装程序
echo [4/4] 正在打包安装程序...
echo.
echo [计时] 开始压缩 !time!
"%ISCC%" !ISCC_MODE! /DAppVersion=%APP_VERSION% %ISCC_EXTRA% "%ROOT_DIR%\installer\Lumi.iss"
if !errorlevel! neq 0 (
    echo.
    echo [失败] 安装程序打包失败，请检查上方 Inno Setup 输出。
    pause
    exit /b 1
)

echo.
echo ============================================
echo [计时] 完成压缩 !time!
echo   打包成功！安装包输出路径：
echo   %ROOT_DIR%\dist\Lumi-Setup-%APP_VERSION%!SUFFIX!.exe
echo ============================================
echo.

choice /C YN /M "是否打开输出目录 (dist)"
if !errorlevel! equ 1 (
    explorer "%ROOT_DIR%\dist"
)

echo.
echo 全部完成。
pause
exit /b 0

:find_iscc
set "ISCC="
for /f "delims=" %%I in ('where iscc.exe 2^>nul') do (
    if not defined ISCC set "ISCC=%%I"
)
if not defined ISCC if exist "%ProgramFiles(x86)%\Inno Setup 7\ISCC.exe" set "ISCC=%ProgramFiles(x86)%\Inno Setup 7\ISCC.exe"
if not defined ISCC if exist "%ProgramFiles%\Inno Setup 7\ISCC.exe" set "ISCC=%ProgramFiles%\Inno Setup 7\ISCC.exe"
if not defined ISCC if exist "%LocalAppData%\Programs\Inno Setup 7\ISCC.exe" set "ISCC=%LocalAppData%\Programs\Inno Setup 7\ISCC.exe"
if not defined ISCC if exist "%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" set "ISCC=%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe"
if not defined ISCC if exist "%ProgramFiles%\Inno Setup 6\ISCC.exe" set "ISCC=%ProgramFiles%\Inno Setup 6\ISCC.exe"
if not defined ISCC if exist "%LocalAppData%\Programs\Inno Setup 6\ISCC.exe" set "ISCC=%LocalAppData%\Programs\Inno Setup 6\ISCC.exe"
if not defined ISCC if exist "%ProgramFiles(x86)%\Inno Setup 5\ISCC.exe" set "ISCC=%ProgramFiles(x86)%\Inno Setup 5\ISCC.exe"
exit /b 0
