@echo off
setlocal
cd /d "%~dp0"
call build.bat
if errorlevel 1 exit /b 1
start "" "%~dp0target\debug\LumiPet.exe"
