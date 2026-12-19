@echo off
setlocal
title Building Lumen
cd /d "%~dp0"
echo.
echo  ===== Building Lumen for Windows =====
echo  (Easier: download the ready-made Lumen.exe from the GitHub "Releases" page instead.)
echo.

where cargo >nul 2>nul
if errorlevel 1 (
  echo  Rust is not installed. Install it from https://rustup.rs and run this again.
  pause
  exit /b 1
)

echo  Fetching the pinned tool versions ^(checksums are verified^)...
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\fetch-tools.ps1 || goto :fail

echo.
echo  Compiling ^(first time takes a few minutes^)...
cargo build --release || goto :fail

if not exist dist mkdir dist
copy /y target\release\lumen.exe dist\Lumen.exe >nul
echo.
echo  Done!  %cd%\dist\Lumen.exe
pause
exit /b 0

:fail
echo.
echo  Build failed - see the messages above.
pause
exit /b 1
