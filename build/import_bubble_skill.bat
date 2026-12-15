@echo off
chcp 65001 >nul
setlocal
cd /d "%~dp0.."
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\scripts\import_bubble_skill.ps1" -SourcePath "%~1"
set "EXIT_CODE=%errorlevel%"
echo.
pause
exit /b %EXIT_CODE%
