@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion

:: 切换到脚本所在目录（项目根目录）
cd /d "%~dp0.."

:: 选择构建模式：支持传入 --fast 或 --dist/--full，无参双击时交互选择（默认推荐快速编译）
set "BUILD_MODE="
set "CARGO_EXTRA="
for %%A in (%*) do (
    if /I "%%~A"=="--fast" (
        set "BUILD_MODE=fast"
    ) else if /I "%%~A"=="--dist" (
        set "BUILD_MODE=release"
    ) else if /I "%%~A"=="--full" (
        set "BUILD_MODE=release"
    ) else (
        set "CARGO_EXTRA=!CARGO_EXTRA! %%A"
    )
)

echo ============================================
echo   Lumi (微光) Release 编译脚本
echo ============================================
echo 当前项目根目录：%CD%
echo.

if not defined BUILD_MODE (
    echo 请选择编译模式：
    echo   [1] 快速编译（推荐，日常开发测试：关闭 LTO + 增量编译，速度快 3~6 倍）
    echo   [2] 完整 Release（正式发版优化：开启 ThinLTO，体积更小）
    echo.
    choice /C 12 /N /M "请输入选项 [1/2]: "
    if !errorlevel! equ 2 (
        set "BUILD_MODE=release"
    ) else (
        set "BUILD_MODE=fast"
    )
    echo.
)

if /I "!BUILD_MODE!"=="release" (
    set "OUT_DIR=%CD%\target\release"
    set "PROFILE_ARGS=--release"
    set "MODE_LABEL=完整 Release (ThinLTO)"
) else (
    set "OUT_DIR=%CD%\target\release-fast"
    set "PROFILE_ARGS=--profile release-fast"
    set "MODE_LABEL=快速编译 (release-fast)"
)
set "EXE_PATH=!OUT_DIR!\lumi.exe"
echo 当前编译模式：!MODE_LABEL!
echo.

:: 1. 检测并关闭正在运行的 lumi.exe / lumi-settings.exe / 旧版 aetherbar.exe，避免覆盖输出文件时被占用
set "WAS_RUNNING=0"
for %%P in (lumi.exe lumi-settings.exe aetherbar.exe) do (
    tasklist /FI "IMAGENAME eq %%P" 2>nul | find /I "%%P" >nul
    if !errorlevel! equ 0 (
        set "WAS_RUNNING=1"
        echo [1/3] 检测到 %%P 正在运行，正在停止...
        taskkill /IM %%P /F >nul 2>&1
        if !errorlevel! neq 0 (
            echo [警告] 无法停止 %%P，请手动退出后重试，或右键“以管理员身份运行”。
            pause
            exit /b 1
        )
        timeout /t 1 /nobreak >nul
        echo [完成] 已停止旧进程 %%P。
    )
)
if "!WAS_RUNNING!"=="0" (
    echo [1/3] 未检测到运行中的 lumi.exe。
)

:: 2. 清理 target\debug 缓存（保留 target\release，避免磁盘持续膨胀且不影响 Release 增量编译）
echo.
if exist "%CD%\target\debug" (
    echo [2/3] 正在清理 target\debug 缓存...
    rd /s /q "%CD%\target\debug" 2>nul
    if exist "%CD%\target\debug" (
        echo [警告] target\debug 部分文件可能正被占用，未能完全删除，将继续编译。
    ) else (
        echo [完成] 已清理 target\debug。
    )
) else (
    echo [2/3] 未检测到 target\debug，跳过清理。
)

echo.
echo [3/3] 正在执行 cargo build !PROFILE_ARGS! -p lumi -p lumi-settings -p lumi-taskbar-tap!CARGO_EXTRA! ...
echo.
cargo build !PROFILE_ARGS! -p lumi -p lumi-settings -p lumi-taskbar-tap!CARGO_EXTRA!
if !errorlevel! neq 0 (
    echo.
    echo [失败] 编译出错，请检查上方错误信息。
    pause
    exit /b 1
)

echo.
echo 编译成功！输出目录：
echo       !OUT_DIR!
echo       !EXE_PATH!
echo.

choice /C YN /M "是否立即启动 lumi.exe"
if !errorlevel! equ 1 (
    if exist "!EXE_PATH!" (
        echo 正在启动 lumi.exe ...
        start "" /D "!OUT_DIR!" "!EXE_PATH!"
    ) else (
        echo [错误] 未找到输出文件：!EXE_PATH!
    )
)

echo.
echo 全部完成。
pause
