@echo off
setlocal
cargo build --release
if errorlevel 1 exit /b %errorlevel%
if not exist dist mkdir dist
copy /Y target\release\MiaoTyper.exe dist\MiaoTyper.exe >nul
echo.
echo Build finished. EXE location: dist\MiaoTyper.exe
pause
