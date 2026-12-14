[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$registryKey = 'HKCU:\Software\Classes\Directory\shell\DIYFolderColor'
$registryNative = 'HKCU\Software\Classes\Directory\shell\DIYFolderColor'
$backgroundRegistryKey = 'HKCU:\Software\Classes\Directory\Background\shell\DIYFolderColorSort'
$backgroundRegistryNative = 'HKCU\Software\Classes\Directory\Background\shell\DIYFolderColorSort'
$syncRegistryKey = 'HKCU:\Software\Classes\Directory\Background\shell\DIYFolderColorSync'
$syncRegistryNative = 'HKCU\Software\Classes\Directory\Background\shell\DIYFolderColorSync'
$deployRoot = Join-Path $env:LOCALAPPDATA 'DIYWindows\FolderColor'
$isolatedUninstaller = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) 'Uninstall-IsolatedSort.ps1'
$explorerUninstaller = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) 'Uninstall-ExplorerIntegration.ps1'

if (Test-Path -LiteralPath $explorerUninstaller -PathType Leaf) {
    & $explorerUninstaller
}

if (Test-Path -LiteralPath $isolatedUninstaller -PathType Leaf) {
    & $isolatedUninstaller -DoNotRestoreLegacy
}

if (!(Test-Path -LiteralPath $registryKey) -and !(Test-Path -LiteralPath $backgroundRegistryKey) -and !(Test-Path -LiteralPath $syncRegistryKey)) {
    Write-Host '文件夹颜色右键菜单尚未安装。'
    exit 0
}

$backupDir = Join-Path $deployRoot 'registry-backups'
New-Item -ItemType Directory -Path $backupDir -Force | Out-Null
$targets = @(
    @{ Key = $registryKey; Native = $registryNative; Name = 'folder'; Backup = $null },
    @{ Key = $backgroundRegistryKey; Native = $backgroundRegistryNative; Name = 'background'; Backup = $null },
    @{ Key = $syncRegistryKey; Native = $syncRegistryNative; Name = 'sync'; Backup = $null }
)

# 在删除任何内容前，先完成全部归属校验。
foreach ($target in $targets) {
    if (!(Test-Path -LiteralPath $target.Key)) {
        continue
    }
    $owner = (Get-ItemProperty -LiteralPath $target.Key -Name 'Owner' -ErrorAction SilentlyContinue).Owner
    if ($owner -ne 'DIYWindows.FolderColor') {
        throw "注册表项不属于本工具，拒绝删除：$($target.Key)"
    }
}

# 全部导出成功后才进入删除阶段。
foreach ($target in $targets) {
    if (!(Test-Path -LiteralPath $target.Key)) {
        continue
    }
    $backupFile = Join-Path $backupDir ('before-uninstall-' + $target.Name + '-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff') + '-' + [guid]::NewGuid().ToString('N') + '.reg')
    & reg.exe export $target.Native $backupFile /y | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "卸载前注册表备份失败，未继续：$($target.Key)"
    }
    $target.Backup = $backupFile
}

try {
    foreach ($target in $targets) {
        if (Test-Path -LiteralPath $target.Key) {
            Remove-Item -LiteralPath $target.Key -Recurse
        }
    }
} catch {
    $uninstallError = $_
    foreach ($target in $targets) {
        if ($target.Backup -and (Test-Path -LiteralPath $target.Backup -PathType Leaf)) {
            & reg.exe import $target.Backup | Out-Null
            if ($LASTEXITCODE -ne 0) {
                Write-Warning "注册表回滚导入失败：$($target.Backup)"
            }
        }
    }
    throw $uninstallError
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FolderColorShellRefreshUninstall {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(uint eventId, uint flags, IntPtr item1, IntPtr item2);
}
'@
[FolderColorShellRefreshUninstall]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)

Write-Host '右键菜单已卸载。已着色文件夹、图标资源和恢复备份均被保留。'
