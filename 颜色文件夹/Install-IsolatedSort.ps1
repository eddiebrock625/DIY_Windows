[CmdletBinding()]
param([switch]$SkipRefresh)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$sourceDll = Join-Path $root 'bin\FolderColorSortCommand.dll'
$testHost = Join-Path $root 'build\sort-command\SortCommandTest.exe'
$deployRoot = Join-Path $env:LOCALAPPDATA 'DIYWindows\FolderColor'
$backupRoot = Join-Path $deployRoot 'registry-backups'
$backgroundClsid = '{5D83B866-674B-49F8-A2BD-D62E5CB06316}'
$siblingClsid = '{E1466F0C-337F-4F0B-8EC3-EC4DC4A2D608}'
$appId = '{3A416BD1-3814-4E51-8D1C-71A3036AF964}'
$backgroundClsidKey = "HKCU:\Software\Classes\CLSID\$backgroundClsid"
$siblingClsidKey = "HKCU:\Software\Classes\CLSID\$siblingClsid"
$appIdKey = "HKCU:\Software\Classes\AppID\$appId"
$backgroundKey = 'HKCU:\Software\Classes\Directory\Background\shell\DIYFolderColorSort'
$siblingKey = 'HKCU:\Software\Classes\Directory\shell\DIYFolderColor\shell\09SortSiblings'
$folderRoot = 'HKCU:\Software\Classes\Directory\shell\DIYFolderColor'
$owner = 'DIYWindows.FolderColor'

foreach ($required in @($sourceDll, $testHost)) {
    if (!(Test-Path -LiteralPath $required -PathType Leaf)) { throw "Missing isolated-sort file: $required" }
}
if (!(Test-Path -LiteralPath $folderRoot)) { throw 'Install the base folder-color menu before isolated sorting.' }
$folderOwner = (Get-ItemProperty -LiteralPath $folderRoot -Name Owner -ErrorAction SilentlyContinue).Owner
if ($folderOwner -ne $owner) { throw "Folder menu is not owned by this tool: $folderRoot" }

foreach ($key in @($backgroundClsidKey, $siblingClsidKey, $appIdKey, $backgroundKey)) {
    if (!(Test-Path -LiteralPath $key)) { continue }
    $existingOwner = (Get-ItemProperty -LiteralPath $key -Name Owner -ErrorAction SilentlyContinue).Owner
    if ($existingOwner -eq $owner) { continue }
    if ($key -eq $backgroundClsidKey) {
        $inproc = Join-Path $key 'InprocServer32'
        $existingDll = if (Test-Path -LiteralPath $inproc) { (Get-Item -LiteralPath $inproc).GetValue('') } else { $null }
        if ($existingDll -eq $sourceDll) { continue }
    }
    throw "Registry key is owned by another component: $key"
}

New-Item -ItemType Directory -Path $deployRoot, $backupRoot -Force | Out-Null
$hash = (Get-FileHash -LiteralPath $sourceDll -Algorithm SHA256).Hash
$deployedDll = Join-Path $deployRoot ("FolderColorSortCommand-$hash.dll")
if (!(Test-Path -LiteralPath $deployedDll -PathType Leaf)) {
    Copy-Item -LiteralPath $sourceDll -Destination $deployedDll
}
if ((Get-FileHash -LiteralPath $deployedDll -Algorithm SHA256).Hash -ne $hash) {
    throw 'Deployed DLL hash verification failed.'
}

$targets = @(
    @{ Key = $backgroundClsidKey; Native = "HKCU\Software\Classes\CLSID\$backgroundClsid"; Name = 'background-clsid'; Backup = $null },
    @{ Key = $siblingClsidKey; Native = "HKCU\Software\Classes\CLSID\$siblingClsid"; Name = 'sibling-clsid'; Backup = $null },
    @{ Key = $appIdKey; Native = "HKCU\Software\Classes\AppID\$appId"; Name = 'appid'; Backup = $null },
    @{ Key = $backgroundKey; Native = 'HKCU\Software\Classes\Directory\Background\shell\DIYFolderColorSort'; Name = 'background-menu'; Backup = $null },
    @{ Key = $siblingKey; Native = 'HKCU\Software\Classes\Directory\shell\DIYFolderColor\shell\09SortSiblings'; Name = 'sibling-menu'; Backup = $null }
)
foreach ($target in $targets) {
    if (!(Test-Path -LiteralPath $target.Key)) { continue }
    $backup = Join-Path $backupRoot ('before-delegate-' + $target.Name + '-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff') + '-' + [guid]::NewGuid().ToString('N') + '.reg')
    & reg.exe export $target.Native $backup /y | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Registry backup failed: $($target.Key)" }
    $target.Backup = $backup
}

try {
    foreach ($target in $targets) {
        if (Test-Path -LiteralPath $target.Key) { Remove-Item -LiteralPath $target.Key -Recurse -Force }
    }

    foreach ($class in @(
        @{ Key = $backgroundClsidKey; Name = 'DIYWindows FolderColor current-folder sort command' },
        @{ Key = $siblingClsidKey; Name = 'DIYWindows FolderColor sibling sort command' }
    )) {
        $inprocKey = Join-Path $class.Key 'InprocServer32'
        New-Item -Path $inprocKey -Force | Out-Null
        Set-Item -LiteralPath $class.Key -Value $class.Name
        Set-ItemProperty -LiteralPath $class.Key -Name AppID -Value $appId
        Set-ItemProperty -LiteralPath $class.Key -Name Owner -Value $owner
        Set-Item -LiteralPath $inprocKey -Value $deployedDll
        Set-ItemProperty -LiteralPath $inprocKey -Name ThreadingModel -Value 'Apartment'
    }

    New-Item -Path $appIdKey -Force | Out-Null
    Set-Item -LiteralPath $appIdKey -Value 'DIYWindows FolderColor isolated COM surrogate'
    New-ItemProperty -LiteralPath $appIdKey -Name DllSurrogate -PropertyType String -Value '' | Out-Null
    Set-ItemProperty -LiteralPath $appIdKey -Name Owner -Value $owner

    $backgroundCommand = Join-Path $backgroundKey 'command'
    New-Item -Path $backgroundCommand -Force | Out-Null
    Set-ItemProperty -LiteralPath $backgroundKey -Name MUIVerb -Value '按颜色排序当前文件夹'
    Set-ItemProperty -LiteralPath $backgroundKey -Name Icon -Value (Join-Path $deployRoot 'icons\blue.ico')
    Set-ItemProperty -LiteralPath $backgroundKey -Name Owner -Value $owner
    Set-Item -LiteralPath $backgroundCommand -Value ''
    Set-ItemProperty -LiteralPath $backgroundCommand -Name DelegateExecute -Value $backgroundClsid

    $siblingCommand = Join-Path $siblingKey 'command'
    New-Item -Path $siblingCommand -Force | Out-Null
    Set-ItemProperty -LiteralPath $siblingKey -Name MUIVerb -Value '按颜色排序同级文件夹'
    Set-ItemProperty -LiteralPath $siblingKey -Name CommandFlags -Value 0x20 -Type DWord
    Set-ItemProperty -LiteralPath $siblingKey -Name Icon -Value (Join-Path $deployRoot 'icons\blue.ico')
    Set-Item -LiteralPath $siblingCommand -Value ''
    Set-ItemProperty -LiteralPath $siblingCommand -Name DelegateExecute -Value $siblingClsid

    & $testHost --activate
    if ($LASTEXITCODE -ne 0) { throw "Out-of-process activation failed: $LASTEXITCODE" }
    $surrogate = @(Get-CimInstance Win32_Process -Filter "Name='dllhost.exe'" | Where-Object {
        $_.CommandLine -and ($_.CommandLine -match [regex]::Escape($appId) -or $_.CommandLine -match [regex]::Escape($appId.Trim('{}')))
    })
    if ($surrogate.Count -gt 1) { throw 'More than one surrogate process was activated for the private AppID.' }
} catch {
    $failure = $_
    foreach ($target in $targets) {
        if (Test-Path -LiteralPath $target.Key) { Remove-Item -LiteralPath $target.Key -Recurse -Force -ErrorAction SilentlyContinue }
    }
    foreach ($target in $targets) {
        if ($target.Backup -and (Test-Path -LiteralPath $target.Backup -PathType Leaf)) {
            & reg.exe import $target.Backup | Out-Null
        }
    }
    throw $failure
}

if (!$SkipRefresh) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class DelegateSortShellRefresh {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(uint eventId, uint flags, IntPtr item1, IntPtr item2);
}
'@
    [DelegateSortShellRefresh]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
}

Write-Host "Installed DelegateExecute isolated sorting: $deployedDll"
Write-Host "DLL SHA-256: $hash"
Write-Host 'The DLL explicitly refuses direct loading by explorer.exe.'
