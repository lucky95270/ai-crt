@echo off
rem Launch AI CRT in desktop mode: serves the browser UI on loopback and
rem opens the default browser. Extra arguments are passed through.
setlocal
cd /d "%~dp0"
"%~dp0ai-crt.exe" desktop %*
