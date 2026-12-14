[CmdletBinding()]
param([switch]$NoElevation)

$ErrorActionPreference = 'Stop'

function ConvertTo-HexString {
    param([byte[]]$Bytes)
    ([BitConverter]::ToString($Bytes)).Replace('-', '')
}

function Write-Utf8Json {
    param([object]$Value, [string]$Path, [int]$Depth = 6)
    $json = $Value | ConvertTo-Json -Depth $Depth
    [IO.File]::WriteAllText($Path, $json, [Text.UTF8Encoding]::new($false))
}

function Test-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (!(Test-Administrator)) {
    if ($NoElevation) { throw '卸载“颜色”Shell 属性需要管理员权限。' }
    Write-Host '即将请求管理员权限，用于恢复 Windows Explorer 属性架构和视图模板。'
    $hostExecutable = (Get-Process -Id $PID).Path
    $arguments = @(
        '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $PSCommandPath + '"'), '-NoElevation'
    )
    $process = Start-Process -FilePath $hostExecutable -Verb RunAs -ArgumentList $arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "资源管理器适配卸载失败，退出码：$($process.ExitCode)" }
    exit 0
}

$statePath = Join-Path $env:ProgramData 'DIYWindows\FolderColor\ExplorerIntegration-state.json'
$owner = 'DIYWindows.FolderColor'
if (!(Test-Path -LiteralPath $statePath -PathType Leaf)) {
    Write-Host '资源管理器“颜色”排序/分组适配尚未安装。'
    exit 0
}

$state = Get-Content -Raw -LiteralPath $statePath | ConvertFrom-Json
if ($state.Owner -ne $owner) { throw "状态文件不属于本工具，拒绝卸载：$statePath" }

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FolderColorPropertySchemaUninstallNative {
    [DllImport("propsys.dll", CharSet = CharSet.Unicode)]
    public static extern int PSUnregisterPropertySchema(string path);
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(uint eventId, uint flags, IntPtr item1, IntPtr item2);
}
'@

$conflicts = [Collections.Generic.List[string]]::new()
$folderTypeOwnerValue = 'DIYWindowsFolderColorOwner'

function Get-RegistryTreeHash {
    param([string]$RootPath)
    if (!(Test-Path -LiteralPath $RootPath -PathType Container)) { return $null }
    $records = [Collections.Generic.List[object]]::new()
    function Add-RegistryHashRecords {
        param([string]$Path, [string]$RelativePath, [Collections.Generic.List[object]]$Output)
        $key = Get-Item -LiteralPath $Path
        $Output.Add([ordered]@{ Type = 'Key'; Path = $RelativePath })
        foreach ($valueName in @($key.GetValueNames() | Sort-Object)) {
            $value = $key.GetValue($valueName, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $kind = $key.GetValueKind($valueName).ToString()
            $encoded = if ($value -is [byte[]]) {
                [Convert]::ToBase64String($value)
            } elseif ($value -is [string[]]) {
                @($value)
            } else {
                $value
            }
            $Output.Add([ordered]@{ Type = 'Value'; Path = $RelativePath; Name = $valueName; Kind = $kind; Data = $encoded })
        }
        foreach ($child in @(Get-ChildItem -LiteralPath $Path | Sort-Object PSChildName)) {
            $childRelative = if ($RelativePath) { $RelativePath + '\' + $child.PSChildName } else { $child.PSChildName }
            Add-RegistryHashRecords -Path $child.PSPath -RelativePath $childRelative -Output $Output
        }
    }
    Add-RegistryHashRecords -Path $RootPath -RelativePath '' -Output $records
    $json = $records | ConvertTo-Json -Depth 8 -Compress
    $bytes = [Text.Encoding]::UTF8.GetBytes($json)
    $sha = [Security.Cryptography.SHA256]::Create()
    try { ConvertTo-HexString ($sha.ComputeHash($bytes)) } finally { $sha.Dispose() }
}

function Remove-ColorColumnEntry {
    param([string]$ColumnList)
    if ([string]::IsNullOrWhiteSpace($ColumnList) -or !$ColumnList.StartsWith('prop:', [StringComparison]::OrdinalIgnoreCase)) {
        return $ColumnList
    }
    $kept = @($ColumnList.Substring(5).Split(';', [StringSplitOptions]::RemoveEmptyEntries) | Where-Object {
        $_ -notmatch [regex]::Escape($state.CanonicalName) + '$'
    })
    'prop:' + ($kept -join ';')
}

if ([int]$state.Version -ge 2 -and @($state.UserFolderTypeKeys).Count) {
    foreach ($entry in $state.UserFolderTypeKeys) {
        $registryPath = 'Registry::' + $entry.Key
        if (!(Test-Path -LiteralPath $registryPath -PathType Container)) {
            $conflicts.Add("用户级 Explorer 模板已不存在：$($entry.Key)")
            continue
        }
        $targetOwner = (Get-ItemProperty -LiteralPath $registryPath -Name $folderTypeOwnerValue -ErrorAction SilentlyContinue).$folderTypeOwnerValue
        $currentHash = Get-RegistryTreeHash $registryPath
        if ($targetOwner -eq $owner -and $currentHash -eq $entry.InstalledHash) {
            Remove-Item -LiteralPath $registryPath -Recurse -Force
            continue
        }

        foreach ($change in @($state.Changes | Where-Object { $_.FolderTypeKey -eq $entry.Key })) {
            $changePath = 'Registry::' + $change.Key
            if (!(Test-Path -LiteralPath $changePath -PathType Container)) { continue }
            $current = (Get-ItemProperty -LiteralPath $changePath -Name $change.Name -ErrorAction SilentlyContinue).$($change.Name)
            $withoutColor = Remove-ColorColumnEntry ([string]$current)
            if ($withoutColor -ne [string]$current) {
                Set-ItemProperty -LiteralPath $changePath -Name $change.Name -Value $withoutColor
            }
        }
        if ($targetOwner -eq $owner) {
            Remove-ItemProperty -LiteralPath $registryPath -Name $folderTypeOwnerValue -ErrorAction SilentlyContinue
        }
        $conflicts.Add("用户级模板已被其他程序修改：仅移除颜色列并保留其余内容：$($entry.Key)")
    }
} else {
    foreach ($change in $state.Changes) {
        $registryPath = 'Registry::' + $change.Key
        if (!(Test-Path -LiteralPath $registryPath)) {
            $conflicts.Add("注册表项已不存在：$($change.Key)")
            continue
        }
        $current = (Get-ItemProperty -LiteralPath $registryPath -Name $change.Name -ErrorAction SilentlyContinue).$($change.Name)
        if ([string]$current -eq [string]$change.Installed) {
            Set-ItemProperty -LiteralPath $registryPath -Name $change.Name -Value $change.Previous
        } elseif ([string]$current -ne [string]$change.Previous) {
            $withoutColor = Remove-ColorColumnEntry ([string]$current)
            if ($withoutColor -ne [string]$current) {
                Set-ItemProperty -LiteralPath $registryPath -Name $change.Name -Value $withoutColor
                $conflicts.Add("保留了其他程序的改动，仅移除颜色列：$($change.Key)\$($change.Name)")
            } else {
                $conflicts.Add("其他程序已修改且颜色列已不存在，未覆盖：$($change.Key)\$($change.Name)")
            }
        }
    }
}

if (Test-Path -LiteralPath $state.SchemaPath -PathType Leaf) {
    $result = [FolderColorPropertySchemaUninstallNative]::PSUnregisterPropertySchema($state.SchemaPath)
    if ($result -lt 0) {
        $hex = [BitConverter]::ToUInt32([BitConverter]::GetBytes($result), 0).ToString('X8')
        throw "注销颜色属性架构失败，HRESULT=0x$hex"
    }
    $currentHash = (Get-FileHash -LiteralPath $state.SchemaPath -Algorithm SHA256).Hash
    if ($currentHash -eq $state.SchemaHash) {
        Remove-Item -LiteralPath $state.SchemaPath -Force
    } else {
        $conflicts.Add("属性架构文件已变化，未删除：$($state.SchemaPath)")
    }
}

$state.Status = 'Uninstalled'
Write-Utf8Json -Value $state -Path $statePath
[FolderColorPropertySchemaUninstallNative]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)

Write-Host '已卸载 Explorer“颜色”排序/分组适配，并恢复安装前的视图模板。'
if ($conflicts.Count) {
    Write-Warning ($conflicts -join [Environment]::NewLine)
}
Write-Warning 'Explorer 会缓存属性架构和 FolderTypes。卸载器没有强制结束桌面进程；请在任务管理器中右键“Windows 资源管理器”并选择“重新启动”（仅关闭窗口不够）。'
