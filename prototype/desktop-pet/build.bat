@echo off
setlocal
cd /d "%~dp0"
cargo build --locked --target-dir target
exit /b %errorlevel%
