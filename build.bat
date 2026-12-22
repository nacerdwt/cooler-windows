@echo off
rem Builds Cooler Windows in release mode (small and fast).
cd /d "%~dp0"
where cargo >nul 2>nul
if errorlevel 1 (
  echo Rust is not installed. Get it from https://rustup.rs and run this again.
  pause
  exit /b 1
)
cargo build --release
if errorlevel 1 (
  echo.
  echo The build failed. Copy the red error text above and send it to Claude.
  pause
  exit /b 1
)
echo.
echo Done. Your programs are in target\release\
echo   cooler-windows.exe  - settings window (start this one)
echo   cooler-engine.exe   - background engine
echo   cooler-shell.exe    - the new desktop: island, dock, corner and widgets
echo   cooler_tap.dll      - taskbar helper (keep it next to the engine)
pause
