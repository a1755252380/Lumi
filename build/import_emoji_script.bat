@echo off
setlocal
chcp 65001 >nul
set "SCRIPT_PS1=%~dp0import_emoji_script.ps1"
if not exist "%SCRIPT_PS1%" (
    echo [ERROR] Script not found: %SCRIPT_PS1%
    if "%AETHER_NO_PAUSE%"=="" pause
    exit /b 1
)
powershell -NoProfile -ExecutionPolicy Bypass -File "%SCRIPT_PS1%" %*
set "EXIT_CODE=%ERRORLEVEL%"
echo.
if "%AETHER_NO_PAUSE%"=="" pause
exit /b %EXIT_CODE%
