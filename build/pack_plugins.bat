@echo off
chcp 65001 >nul
setlocal
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\scripts\pack_plugins.ps1" -Interactive %*
set "PACK_RESULT=%ERRORLEVEL%"
echo.
pause
exit /b %PACK_RESULT%
