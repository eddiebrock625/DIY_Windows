[CmdletBinding()]
param(
    [switch]$SkipExplorerIntegration,
    [switch]$PreflightOnly
)

$ErrorActionPreference = 'Stop'
$productId = 'DIYWindows.FolderColor'
$sourceRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$sourceExecutable = Join-Path $sourceRoot 'bin\FolderColor.exe'
$sourceIcons = Join-Path $sourceRoot 'bin\icons'
$explorerInstaller = Join-Path $sourceRoot 'Install-ExplorerIntegration.ps1'
$sourceMenuUpdater = Join-Path $sourceRoot 'Update-ContextMenu.ps1'
$sourcePresetImporter = Join-Path $sourceRoot 'Import-ColorPreset.ps1'

$deployRoot = Join-Path $env:LOCALAPPDATA 'DIYWindows\FolderColor'
$deployIcons = Join-Path $deployRoot 'icons'
$deployExecutable = Join-Path $deployRoot 'FolderColor.exe'
$installStatePath = Join-Path $deployRoot 'install-state.json'
$deployedMenuUpdater = Join-Path $deployRoot 'Update-ContextMenu.ps1'
$deployedPresetImporter = Join-Path $deployRoot 'Import-ColorPreset.ps1'
$registryKey = 'HKCU:\Software\Classes\Directory\shell\DIYFolderColor'
$registryNative = 'HKCU\Software\Classes\Directory\shell\DIYFolderColor'
$legacyBackgroundKey = 'HKCU:\Software\Classes\Directory\Background\shell\DIYFolderColorSort'
$legacyBackgroundNative = 'HKCU\Software\Classes\Directory\Background\shell\DIYFolderColorSort'
$syncRegistryKey = 'HKCU:\Software\Classes\Directory\Background\shell\DIYFolderColorSync'
$syncRegistryNative = 'HKCU\Software\Classes\Directory\Background\shell\DIYFolderColorSync'
$expectedIcons = @('red', 'orange', 'yellow', 'green', 'blue', 'purple', 'gray')

function Write-Utf8Json {
    param([object]$Value, [string]$Path, [int]$Depth = 8)
    $json = $Value | ConvertTo-Json -Depth $Depth
    [IO.File]::WriteAllText($Path, $json, [Text.UTF8Encoding]::new($false))
}

function Assert-PlainDirectory {
    param([string]$Path, [string]$Description)
    if (!(Test-Path -LiteralPath $Path)) { return }
    $item = Get-Item -Force -LiteralPath $Path
    if (!$item.PSIsContainer) { throw "$Description 不是目录：$Path" }
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "$Description 是重解析点，拒绝使用：$Path"
    }
}

function Copy-VerifiedFile {
    param([string]$Source, [string]$Destination)
    $temporary = $Destination + '.new-' + [guid]::NewGuid().ToString('N')
    try {
        Copy-Item -LiteralPath $Source -Destination $temporary -Force
        $sourceHash = (Get-FileHash -LiteralPath $Source -Algorithm SHA256).Hash
        $temporaryHash = (Get-FileHash -LiteralPath $temporary -Algorithm SHA256).Hash
        if ($sourceHash -ne $temporaryHash) { throw "部署文件哈希不一致：$Destination" }
        Move-Item -LiteralPath $temporary -Destination $Destination -Force
        if ((Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash -ne $sourceHash) {
            throw "部署后复核失败：$Destination"
        }
        $sourceHash
    } finally {
        if (Test-Path -LiteralPath $temporary -PathType Leaf) { Remove-Item -LiteralPath $temporary -Force }
    }
}

function Export-RegistryKey {
    param([string]$PowerShellPath, [string]$NativePath, [string]$BackupPath)
    if (!(Test-Path -LiteralPath $PowerShellPath)) { return $false }
    & reg.exe export $NativePath $BackupPath /y | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "注册表备份失败：$PowerShellPath" }
    $true
}

function Restore-RegistryBackup {
    param([string]$BackupPath)
    if (!(Test-Path -LiteralPath $BackupPath -PathType Leaf)) { return }
    & reg.exe import $BackupPath | Out-Null
    if ($LASTEXITCODE -ne 0) { Write-Warning "注册表回滚导入失败：$BackupPath" }
}

# 无副作用预检。
$required = [Collections.Generic.List[string]]::new()
$required.Add($sourceExecutable)
$required.Add($sourceMenuUpdater)
$required.Add($sourcePresetImporter)
$sourceIconFiles = @(Get-ChildItem -LiteralPath $sourceIcons -Recurse -Filter '*.ico' -File)
if ($sourceIconFiles.Count -lt 35) { throw '发布包必须包含 classic/dark/pastel/vivid/current 共至少 35 个 ICO。' }
foreach ($icon in $sourceIconFiles) {
    if ($icon.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "图标不能是重解析点：$($icon.FullName)" }
    $required.Add($icon.FullName)
}
if (!$SkipExplorerIntegration) {
    $required.Add($explorerInstaller)
    $required.Add((Join-Path $sourceRoot 'schema\FolderColor.propdesc'))
    $required.Add((Join-Path $sourceRoot 'Verify-ExplorerPropertySchema.ps1'))
}
foreach ($file in $required) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "缺少必需文件：$file" }
}

$windows = Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$windowsBuild = [int]$windows.CurrentBuildNumber
if ($windowsBuild -lt 10240) { throw "仅支持 Windows 10/11，当前系统构建：$windowsBuild" }
if (![Environment]::Is64BitOperatingSystem) { throw '1.0 版仅支持 64 位 Windows 10/11。' }

$doctorText = (& $sourceExecutable doctor | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($doctorText)) { throw '原生核心环境诊断失败。' }
$doctor = $doctorText | ConvertFrom-Json
if (!$doctor.healthy -or $doctor.architecture -notin @('x64', 'arm64')) {
    throw "原生核心不适合当前环境：$doctorText"
}

$osArchitecture = (Get-ItemProperty -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
if ($doctor.architecture -eq 'arm64' -and $osArchitecture -ne 'ARM64') {
    throw "ARM64 程序不能安装到 $osArchitecture 系统。"
}
if ($doctor.architecture -eq 'x64' -and $osArchitecture -notin @('AMD64', 'ARM64')) {
    throw "x64 程序不能安装到 $osArchitecture 系统。"
}

foreach ($targetKey in @($registryKey, $legacyBackgroundKey, $syncRegistryKey)) {
    if (!(Test-Path -LiteralPath $targetKey)) { continue }
    $owner = (Get-ItemProperty -LiteralPath $targetKey -Name Owner -ErrorAction SilentlyContinue).Owner
    if ($owner -ne $productId) { throw "注册表位置已被其他程序使用，拒绝覆盖：$targetKey" }
}

Assert-PlainDirectory -Path $deployRoot -Description '部署目录'
$signature = Get-AuthenticodeSignature -LiteralPath $sourceExecutable
if ($signature.Status -ne 'Valid') {
    Write-Warning '当前构建尚未使用商业代码签名证书；功能可用，但正式对外发布前必须签名。'
}

Write-Host "预检通过：Windows build $windowsBuild / $osArchitecture / FolderColor $($doctor.version) $($doctor.architecture)"
if ($PreflightOnly) {
    Write-Host '仅执行预检，未修改文件、注册表或 Explorer。'
    exit 0
}

# 可回滚安装事务。
New-Item -ItemType Directory -Path $deployRoot, $deployIcons -Force | Out-Null
Assert-PlainDirectory -Path $deployRoot -Description '部署目录'
Assert-PlainDirectory -Path $deployIcons -Description '图标目录'

$transactionId = [guid]::NewGuid().ToString('N')
$rollbackRoot = Join-Path $deployRoot ('.rollback-' + $transactionId)
$registryBackupRoot = Join-Path $deployRoot 'registry-backups'
New-Item -ItemType Directory -Path $rollbackRoot, $registryBackupRoot -Force | Out-Null
$folderRegistryBackup = Join-Path $registryBackupRoot ("before-install-folder-$transactionId.reg")
$legacyRegistryBackup = Join-Path $registryBackupRoot ("before-install-legacy-$transactionId.reg")
$syncRegistryBackup = Join-Path $registryBackupRoot ("before-install-sync-$transactionId.reg")
$hadFolderRegistry = Export-RegistryKey $registryKey $registryNative $folderRegistryBackup
$hadLegacyRegistry = Export-RegistryKey $legacyBackgroundKey $legacyBackgroundNative $legacyRegistryBackup
$hadSyncRegistry = Export-RegistryKey $syncRegistryKey $syncRegistryNative $syncRegistryBackup

$deployment = [Collections.Generic.List[object]]::new()
$deployment.Add([pscustomobject]@{ Source = $sourceExecutable; Destination = $deployExecutable; Name = 'FolderColor.exe'; Existed = $false; Backup = $null; Hash = $null })
$deployment.Add([pscustomobject]@{ Source = $sourceMenuUpdater; Destination = $deployedMenuUpdater; Name = 'Update-ContextMenu.ps1'; Existed = $false; Backup = $null; Hash = $null })
$deployment.Add([pscustomobject]@{ Source = $sourcePresetImporter; Destination = $deployedPresetImporter; Name = 'Import-ColorPreset.ps1'; Existed = $false; Backup = $null; Hash = $null })
foreach ($icon in $sourceIconFiles) {
    $relativeIcon = $icon.FullName.Substring($sourceIcons.Length + 1)
    $destination = Join-Path $deployIcons $relativeIcon
    $destinationDirectory = Split-Path -Parent $destination
    New-Item -ItemType Directory -Path $destinationDirectory -Force | Out-Null
    Assert-PlainDirectory -Path $destinationDirectory -Description '图标部署目录'
    $deployment.Add([pscustomobject]@{
        Source = $icon.FullName
        Destination = $destination
        Name = "icons\$relativeIcon"
        Existed = $false
        Backup = $null
        Hash = $null
    })
}

$installSucceeded = $false
try {
    foreach ($entry in $deployment) {
        if (Test-Path -LiteralPath $entry.Destination) {
            $existing = Get-Item -Force -LiteralPath $entry.Destination
            if ($existing.PSIsContainer -or ($existing.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw "部署目标类型不安全：$($entry.Destination)"
            }
            $entry.Existed = $true
            $entry.Backup = Join-Path $rollbackRoot ([guid]::NewGuid().ToString('N') + '.bak')
            Copy-Item -LiteralPath $entry.Destination -Destination $entry.Backup
        }
        $entry.Hash = Copy-VerifiedFile -Source $entry.Source -Destination $entry.Destination
    }

    foreach ($targetKey in @($registryKey, $legacyBackgroundKey, $syncRegistryKey)) {
        if (Test-Path -LiteralPath $targetKey) { Remove-Item -LiteralPath $targetKey -Recurse }
    }

    & $deployedMenuUpdater -Executable $deployExecutable | Out-Null

    if (!$SkipExplorerIntegration) { & $explorerInstaller }

    $installedDoctorText = (& $deployExecutable doctor | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) { throw '部署后的原生核心诊断失败。' }
    $installedDoctor = $installedDoctorText | ConvertFrom-Json
    if (!$installedDoctor.healthy -or $installedDoctor.version -ne $doctor.version) {
        throw "部署后诊断结果不一致：$installedDoctorText"
    }

    $state = [ordered]@{
        SchemaVersion = 1
        ProductId = $productId
        ProductVersion = [string]$doctor.version
        Architecture = [string]$doctor.architecture
        WindowsBuild = $windowsBuild
        InstalledAt = (Get-Date).ToUniversalTime().ToString('o')
        ExplorerIntegration = !$SkipExplorerIntegration
        SignatureStatus = [string]$signature.Status
        Files = @($deployment | ForEach-Object { [ordered]@{ Path = $_.Name; SHA256 = $_.Hash } })
    }
    Write-Utf8Json -Value $state -Path $installStatePath
    $installSucceeded = $true
} catch {
    $installError = $_
    if (Test-Path -LiteralPath $registryKey) {
        $owner = (Get-ItemProperty -LiteralPath $registryKey -Name Owner -ErrorAction SilentlyContinue).Owner
        if ($owner -eq $productId) { Remove-Item -LiteralPath $registryKey -Recurse -Force -ErrorAction SilentlyContinue }
    }
    if ($hadFolderRegistry) { Restore-RegistryBackup $folderRegistryBackup }
    if ($hadLegacyRegistry) { Restore-RegistryBackup $legacyRegistryBackup }
    if ($hadSyncRegistry) { Restore-RegistryBackup $syncRegistryBackup }

    for ($index = $deployment.Count - 1; $index -ge 0; $index--) {
        $entry = $deployment[$index]
        if ($entry.Existed -and $entry.Backup -and (Test-Path -LiteralPath $entry.Backup -PathType Leaf)) {
            Copy-Item -LiteralPath $entry.Backup -Destination $entry.Destination -Force -ErrorAction SilentlyContinue
        } elseif (!$entry.Existed -and (Test-Path -LiteralPath $entry.Destination -PathType Leaf)) {
            Remove-Item -LiteralPath $entry.Destination -Force -ErrorAction SilentlyContinue
        }
    }
    throw $installError
} finally {
    if ($installSucceeded -and (Test-Path -LiteralPath $rollbackRoot -PathType Container)) {
        $rollbackItem = Get-Item -Force -LiteralPath $rollbackRoot
        if (!($rollbackItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -and
            $rollbackItem.FullName.StartsWith($deployRoot + '\', [StringComparison]::OrdinalIgnoreCase)) {
            Remove-Item -LiteralPath $rollbackRoot -Recurse -Force
        }
    } elseif (!$installSucceeded -and (Test-Path -LiteralPath $rollbackRoot -PathType Container)) {
        Write-Warning "安装未完成，回滚材料已保留：$rollbackRoot"
    }
}

# 明确清理已知旧运行文件，不扫描其他用户数据。
foreach ($legacyFile in @(
    (Join-Path $deployRoot 'FolderColor.ahk'),
    (Join-Path $deployRoot 'runtime\AutoHotkey64.exe')
)) {
    if (Test-Path -LiteralPath $legacyFile -PathType Leaf) { Remove-Item -LiteralPath $legacyFile -Force }
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FolderColorShellRefresh {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(uint eventId, uint flags, IntPtr item1, IntPtr item2);
}
'@
[FolderColorShellRefresh]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)

Write-Host "文件夹颜色 $($doctor.version) 已安装。"
Write-Host "部署位置：$deployRoot"
Write-Host "诊断命令：`"$deployExecutable`" doctor"
