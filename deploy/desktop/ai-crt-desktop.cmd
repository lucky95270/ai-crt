@echo off
rem Launch AI CRT in desktop mode. Prefers the native window application
rem ("AI CRT.exe"); falls back to the loopback gateway + default browser.
setlocal
cd /d "%~dp0"
if exist "%~dp0AI CRT.exe" (
  start "" "%~dp0AI CRT.exe" %*
  exit /b 0
)
"%~dp0ai-crt.exe" desktop %*
