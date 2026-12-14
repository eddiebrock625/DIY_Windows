[CmdletBinding()]
param(
    [string]$Executable = (Join-Path $env:LOCALAPPDATA 'DIYWindows\FolderColor\FolderColor.exe')
)

$ErrorActionPreference = 'Stop'
$owner = 'DIYWindows.FolderColor'
$folderKey = 'HKCU:\Software\Classes\Directory\shell\DIYFolderColor'
$syncKey = 'HKCU:\Software\Classes\Directory\Background\shell\DIYFolderColorSync'
$deployRoot = Split-Path -Parent $Executable
$iconRoot = Join-Path $deployRoot 'icons'

if (!(Test-Path -LiteralPath $Executable -PathType Leaf)) { throw "缺少原生核心：$Executable" }
$settingsText = (& $Executable settings-get | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($settingsText)) { throw '无法读取文件夹颜色设置。' }
$settings = $settingsText | ConvertFrom-Json

foreach ($key in @($folderKey, $syncKey)) {
    if (!(Test-Path -LiteralPath $key)) { continue }
    $existingOwner = (Get-ItemProperty -LiteralPath $key -Name Owner -ErrorAction SilentlyContinue).Owner
    if ($existingOwner -ne $owner) { throw "右键菜单位置属于其他程序，拒绝覆盖：$key" }
    Remove-Item -LiteralPath $key -Recurse
}

$labels = @{
    red = '红色'; orange = '橙色'; yellow = '黄色'; green = '绿色'
    blue = '蓝色'; purple = '紫色'; gray = '灰色'
}
$enabled = @($settings.enabledColors)
$ordered = @($settings.colorOrder | Where-Object { $enabled -contains $_ })

if ($settings.features.contextMenu) {
    $root = New-Item -Path $folderKey -Force
    $rootLabel = if ($settings.features.master) { '文件夹颜色' } else { '文件夹颜色（已关闭）' }
    Set-ItemProperty -LiteralPath $root.PSPath -Name MUIVerb -Value $rootLabel
    Set-ItemProperty -LiteralPath $root.PSPath -Name Icon -Value (Join-Path $iconRoot 'blue.ico')
    Set-ItemProperty -LiteralPath $root.PSPath -Name SubCommands -Value ''
    Set-ItemProperty -LiteralPath $root.PSPath -Name Owner -Value $owner

    if ($settings.features.master) {
        for ($index = 0; $index -lt $ordered.Count; $index++) {
            $color = [string]$ordered[$index]
            if (!$labels.ContainsKey($color)) { throw "设置包含未知颜色：$color" }
            $itemKey = Join-Path $folderKey ('shell\{0:D2}-{1}' -f ($index + 1), $color)
            $commandKey = Join-Path $itemKey 'command'
            New-Item -Path $commandKey -Force | Out-Null
            Set-ItemProperty -LiteralPath $itemKey -Name MUIVerb -Value $labels[$color]
            Set-ItemProperty -LiteralPath $itemKey -Name Icon -Value (Join-Path $iconRoot "$color.ico")
            Set-Item -LiteralPath $commandKey -Value ('"' + $Executable + '" apply ' + $color + ' "%1"')
        }
    }

    if ($settings.features.master -and $settings.features.syncMenu) {
        $syncItem = Join-Path $folderKey 'shell\90-SyncSiblings'
        $syncCommand = Join-Path $syncItem 'command'
        New-Item -Path $syncCommand -Force | Out-Null
        Set-ItemProperty -LiteralPath $syncItem -Name MUIVerb -Value '同步同级颜色排序'
        Set-ItemProperty -LiteralPath $syncItem -Name CommandFlags -Value 0x20 -Type DWord
        Set-ItemProperty -LiteralPath $syncItem -Name Icon -Value ($env:SystemRoot + '\System32\imageres.dll,-140')
        Set-Item -LiteralPath $syncCommand -Value ('"' + $Executable + '" migrate-parent "%1"')
    }

    $restoreItem = Join-Path $folderKey 'shell\99-Restore'
    $restoreCommand = Join-Path $restoreItem 'command'
    New-Item -Path $restoreCommand -Force | Out-Null
    Set-ItemProperty -LiteralPath $restoreItem -Name MUIVerb -Value '恢复原样'
    Set-ItemProperty -LiteralPath $restoreItem -Name CommandFlags -Value 0x20 -Type DWord
    Set-ItemProperty -LiteralPath $restoreItem -Name Icon -Value ($env:SystemRoot + '\System32\imageres.dll,-3')
    Set-Item -LiteralPath $restoreCommand -Value ('"' + $Executable + '" restore "%1"')
}

if ($settings.features.master -and $settings.features.syncMenu -and $settings.features.explorerMetadata) {
    $root = New-Item -Path $syncKey -Force
    Set-ItemProperty -LiteralPath $root.PSPath -Name MUIVerb -Value '同步当前目录颜色排序'
    Set-ItemProperty -LiteralPath $root.PSPath -Name Icon -Value ($env:SystemRoot + '\System32\imageres.dll,-140')
    Set-ItemProperty -LiteralPath $root.PSPath -Name Owner -Value $owner
    $command = Join-Path $syncKey 'command'
    New-Item -Path $command -Force | Out-Null
    Set-Item -LiteralPath $command -Value ('"' + $Executable + '" migrate-children "%V"')
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FolderColorMenuRefresh {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(uint eventId, uint flags, IntPtr item1, IntPtr item2);
}
'@
[FolderColorMenuRefresh]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)

$settingsText
