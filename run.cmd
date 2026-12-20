@echo off
rem Windows: start run.ps1 regardless of the execution policy (arguments are passed through)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0run.ps1" %*
exit /b %ERRORLEVEL%
