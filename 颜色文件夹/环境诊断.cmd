@echo off
chcp 65001 >nul
"%~dp0bin\FolderColor.exe" doctor
if errorlevel 1 (
  echo.
  echo 环境诊断失败，请保留此窗口内容。
) else (
  echo.
  echo 原生核心诊断通过。
)
where pwsh.exe >nul 2>nul
if errorlevel 1 (
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0安装右键菜单.ps1" -PreflightOnly -SkipExplorerIntegration
) else (
  pwsh.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0安装右键菜单.ps1" -PreflightOnly -SkipExplorerIntegration
)
pause
