@echo off
setlocal
pushd "%~dp0" || exit /b 1
chcp 65001 >nul
ver
echo Architecture %PROCESSOR_ARCHITECTURE% %PROCESSOR_ARCHITEW6432%
reg query "HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion" /v DisplayVersion
"%~dp0TrayHome.exe" --probe
popd
pause