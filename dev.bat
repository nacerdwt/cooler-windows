@echo off
rem Development run: quick build, starts the new desktop and opens the settings window.
rem Like "npm start". Run this again after you change code.
rem The desktop runs in its own black window: close that window to stop it,
rem and your normal taskbar comes back.
cd /d "%~dp0"
where cargo >nul 2>nul
if errorlevel 1 (
  echo Rust is not installed. Get it from https://rustup.rs and run this again.
  pause
  exit /b 1
)
rem Stop the desktop if it is running, so it can be rebuilt.
echo [1/4] Closing the desktop if it is running...
if exist target\debug\cooler-shell.exe target\debug\cooler-shell.exe --stop
rem Stop the engine too (it keeps its file locked while it runs).
rem Only Windows tools here: running the engine itself to stop it could start
rem a new one if the file on disk is an older build.
echo [2/4] Closing the engine if it is running...
"%SystemRoot%\System32\tasklist.exe" /fi "imagename eq cooler-engine.exe" 2>nul | "%SystemRoot%\System32\find.exe" /i "cooler-engine.exe" >nul
if not errorlevel 1 (
  rem Ask it to close (it puts the taskbar back), then insist.
  "%SystemRoot%\System32\taskkill.exe" /im cooler-engine.exe >nul 2>nul
  "%SystemRoot%\System32\timeout.exe" /t 2 /nobreak >nul
  "%SystemRoot%\System32\taskkill.exe" /f /im cooler-engine.exe >nul 2>nul
  "%SystemRoot%\System32\timeout.exe" /t 1 /nobreak >nul
)
echo [3/4] Building...
cargo build
if errorlevel 1 (
  echo.
  echo The build failed. Copy the red error text above and send it to Claude.
  pause
  exit /b 1
)
echo [4/4] Starting the desktop and the settings app...
start "Cooler Windows desktop (close this window to stop it)" target\debug\cooler-shell.exe
cargo run -p cooler-windows
