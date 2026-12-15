@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion

:: 切换到脚本所在目录（项目根目录）
cd /d "%~dp0.."
set "EXE_PATH=%CD%\target\release\lumi.exe"

echo ============================================
echo   Lumi (微光) Release 编译脚本
echo ============================================
echo 当前项目根目录：%CD%
echo.

:: 1. 检测并关闭正在运行的 lumi.exe / 旧版 aetherbar.exe，避免覆盖输出文件时被占用
set "WAS_RUNNING=0"
for %%P in (lumi.exe aetherbar.exe) do (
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
echo [3/3] 正在执行 cargo build --release %* ...
echo.
cargo build --release -p lumi -p lumi-taskbar-tap %*
if !errorlevel! neq 0 (
    echo.
    echo [失败] 编译出错，请检查上方错误信息。
    pause
    exit /b 1
)

echo.
echo 编译成功！输出文件：
echo       %EXE_PATH%
echo.

choice /C YN /M "是否立即启动 lumi.exe"
if !errorlevel! equ 1 (
    if exist "%EXE_PATH%" (
        echo 正在启动 lumi.exe ...
        start "" /D "%CD%\target\release" "%EXE_PATH%"
    ) else (
        echo [错误] 未找到输出文件：%EXE_PATH%
    )
)

echo.
echo 全部完成。
pause
