@echo off
rem Headless gateway mode: exposes the browser client on the given bind
rem address. Set AI_CRT_AUTH_TOKEN before binding a non-loopback address.
setlocal
cd /d "%~dp0"
if "%AI_CRT_BIND%"=="" set "AI_CRT_BIND=127.0.0.1:8787"
"%~dp0ai-crt.exe" serve --bind %AI_CRT_BIND% --web-root "%~dp0web" %*
