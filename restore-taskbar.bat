@echo off
rem Stops the Cooler Windows desktop and brings your normal taskbar back.
cd /d "%~dp0"
if exist target\release\cooler-shell.exe (
  target\release\cooler-shell.exe --stop
) else if exist target\debug\cooler-shell.exe (
  target\debug\cooler-shell.exe --stop
)
echo Your taskbar is back.
timeout /t 2 >nul
