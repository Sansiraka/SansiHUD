@echo off
setlocal
set "SCRIPT_DIR=%~dp0"
pushd "%TEMP%"
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%SCRIPT_DIR%Desinstalar.ps1" %*
set "EXIT_CODE=%errorlevel%"
popd
if not "%EXIT_CODE%"=="0" pause
exit /b %EXIT_CODE%
