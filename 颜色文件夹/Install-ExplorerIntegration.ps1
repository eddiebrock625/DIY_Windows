[CmdletBinding()]
param(
    [switch]$NoElevation,
    [switch]$PlanOnly
)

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

$sourceRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$sourceSchema = Join-Path $sourceRoot 'schema\FolderColor.propdesc'
$sourceExecutable = Join-Path $sourceRoot 'bin\FolderColor.exe'
$schemaVerifier = Join-Path $sourceRoot 'Verify-ExplorerPropertySchema.ps1'
$programRoot = Join-Path $env:ProgramFiles 'DIYWindows\FolderColor'
$installedSchema = Join-Path $programRoot 'FolderColor.propdesc'
$stateRoot = Join-Path $env:ProgramData 'DIYWindows\FolderColor'
$statePath = Join-Path $stateRoot 'ExplorerIntegration-state.json'
$errorLogPath = Join-Path $stateRoot 'ExplorerIntegration-last-error.log'
$deployRoot = Join-Path $env:LOCALAPPDATA 'DIYWindows\FolderColor'
$deployedExecutable = Join-Path $deployRoot 'FolderColor.exe'
$canonicalName = 'DIYWindows.FolderColor.Color'
$formatId = '{D67BD909-8602-4948-9B6D-D5F8FF395DEE}'
$propertyId = 2
$sortCanonicalName = 'DIYWindows.FolderColor.SortRank'
$sortPropertyId = 3
$owner = 'DIYWindows.FolderColor'
$machineFolderTypesRoot = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FolderTypes'
$userFolderTypesRoot = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FolderTypes'
$folderTypeOwnerValue = 'DIYWindowsFolderColorOwner'

if (!(Test-Path -LiteralPath $sourceSchema -PathType Leaf)) { throw "缺少属性架构文件：$sourceSchema" }
if (!(Test-Path -LiteralPath $sourceExecutable -PathType Leaf)) { throw "缺少原生程序：$sourceExecutable" }
if (!(Test-Path -LiteralPath $schemaVerifier -PathType Leaf)) { throw "缺少属性架构验证器：$schemaVerifier" }
[xml]$schemaXml = Get-Content -Raw -LiteralPath $sourceSchema
$propertyNode = @($schemaXml.schema.propertyDescriptionList.propertyDescription | Where-Object { $_.name -eq 'DIYWindows.FolderColor.Color' })
if ($propertyNode.Count -ne 1) { throw '属性架构必须且只能包含一个 DIYWindows.FolderColor.Color 定义。' }
$propertyNode = $propertyNode[0]
$sortPropertyNode = @($schemaXml.schema.propertyDescriptionList.propertyDescription | Where-Object { $_.name -eq $sortCanonicalName })
if ($sortPropertyNode.Count -ne 1) { throw '属性架构必须且只能包含一个 DIYWindows.FolderColor.SortRank 定义。' }
$sortPropertyNode = $sortPropertyNode[0]
if ($schemaXml.schema.schemaVersion -ne '1.0') {
    throw '属性架构 schemaVersion 必须为 1.0，拒绝注册。'
}
if ($propertyNode.name -ne $canonicalName -or $propertyNode.formatID -ne $formatId -or [int]$propertyNode.propID -ne $propertyId) {
    throw '属性架构标识不符合安装器预期，拒绝注册。'
}
if ($sortPropertyNode.formatID -ne $formatId -or [int]$sortPropertyNode.propID -ne $sortPropertyId -or $sortPropertyNode.typeInfo.type -ne 'UInt32') {
    throw '内部排序属性标识或类型不符合安装器预期，拒绝注册。'
}
if ($propertyNode.aliasInfo.sortByAlias -ne ('prop:' + $sortCanonicalName)) {
    throw '颜色属性没有委托给内部排序属性，拒绝注册。'
}
$validDisplayTypes = @('String', 'Number', 'Boolean', 'DateTime', 'Enumerated')
if ([string]$propertyNode.displayInfo.displayType -notin $validDisplayTypes) {
    throw "属性架构 displayType 无效：$($propertyNode.displayInfo.displayType)"
}
if ($propertyNode.displayInfo.displayType -ne 'Enumerated' -or @($propertyNode.displayInfo.enumeratedList.enum).Count -ne 7) {
    throw '颜色属性必须使用包含 7 个值的 Enumerated 显示类型，拒绝注册。'
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FolderColorPropertySchemaNative {
    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    public struct PROPERTYKEY { public Guid fmtid; public UInt32 pid; }
    [DllImport("propsys.dll", CharSet = CharSet.Unicode)]
    public static extern int PSRegisterPropertySchema(string path);
    [DllImport("propsys.dll", CharSet = CharSet.Unicode)]
    public static extern int PSUnregisterPropertySchema(string path);
}
public static class FolderColorExplorerRefreshNative {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(uint eventId, uint flags, IntPtr item1, IntPtr item2);
}
'@

function Assert-HResult {
    param([int]$Result, [string]$Operation)
    if ($Result -lt 0) {
        $hex = [BitConverter]::ToUInt32([BitConverter]::GetBytes($Result), 0).ToString('X8')
        throw "$Operation 失败，HRESULT=0x$hex"
    }
}

function Assert-SchemaRegistration {
    param([int]$Result, [string]$Operation)
    if ($Result -eq 0) { return }
    $hex = [BitConverter]::ToUInt32([BitConverter]::GetBytes($Result), 0).ToString('X8')
    if ($Result -gt 0) {
        Write-Warning "$Operation 返回可恢复的成功码 HRESULT=0x$hex；正在用全新进程验证全部必要能力。"
        return
    }
    throw "$Operation 失败，HRESULT=0x$hex"
}

function Invoke-FreshSchemaVerification {
    $verificationHost = (Get-Process -Id $PID).Path
    if (!(Test-Path -LiteralPath $verificationHost -PathType Leaf)) { throw "找不到属性验证宿主：$verificationHost" }
    & $verificationHost -NoProfile -ExecutionPolicy Bypass -File $schemaVerifier -CanonicalName $canonicalName -FormatId $formatId -PropertyId $propertyId -SortCanonicalName $sortCanonicalName -SortPropertyId $sortPropertyId
    if ($LASTEXITCODE -ne 0) { throw "全新进程属性架构验证失败，退出码：$LASTEXITCODE" }
}

function Add-ColorColumn {
    param([string]$ColumnList)
    if ([string]::IsNullOrWhiteSpace($ColumnList) -or !$ColumnList.StartsWith('prop:', [StringComparison]::OrdinalIgnoreCase)) {
        return $ColumnList
    }
    $entries = [Collections.Generic.List[string]]::new()
    foreach ($entry in $ColumnList.Substring(5).Split(';', [StringSplitOptions]::RemoveEmptyEntries)) {
        if ($entry -notmatch [regex]::Escape($canonicalName) + '$') { $entries.Add($entry) }
    }
    # Preserve every native visible column (flag 0), including cloud sync status,
    # and append Color immediately before the optional/hidden columns (flag 1/2).
    $insertAt = 0
    while ($insertAt -lt $entries.Count -and $entries[$insertAt] -match '^0(?:\(\d+\))?') {
        $insertAt++
    }
    $entries.Insert($insertAt, '0' + $canonicalName)
    'prop:' + ($entries -join ';')
}

function Copy-RegistryTree {
    param([string]$SourcePath, [string]$DestinationPath)
    if (Test-Path -LiteralPath $DestinationPath) { throw "用户级 Explorer 模板已存在，拒绝覆盖：$DestinationPath" }
    New-Item -Path $DestinationPath -Force | Out-Null
    $sourceKey = Get-Item -LiteralPath $SourcePath
    if (!$DestinationPath.StartsWith('HKCU:\', [StringComparison]::OrdinalIgnoreCase)) {
        throw "复制目标不在当前用户注册表范围内：$DestinationPath"
    }
    $destinationRelativePath = $DestinationPath.Substring(6)
    $destinationKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey(
        $destinationRelativePath,
        [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree)
    if ($null -eq $destinationKey) { throw "无法以可写方式打开用户级注册表项：$DestinationPath" }
    try {
        foreach ($valueName in $sourceKey.GetValueNames()) {
            $value = $sourceKey.GetValue($valueName, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $kind = $sourceKey.GetValueKind($valueName)
            $destinationKey.SetValue($valueName, $value, $kind)
        }
    } finally {
        $destinationKey.Dispose()
    }
    foreach ($child in Get-ChildItem -LiteralPath $SourcePath) {
        Copy-RegistryTree -SourcePath $child.PSPath -DestinationPath (Join-Path $DestinationPath $child.PSChildName)
    }
}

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

function Remove-LegacySortRegistration {
    param([switch]$ValidateOnly)
    $legacyTargets = @(
        @{ Key = 'HKCU:\Software\Classes\Directory\Background\shell\DIYFolderColorSort'; OwnerKey = 'HKCU:\Software\Classes\Directory\Background\shell\DIYFolderColorSort' },
        @{ Key = 'HKCU:\Software\Classes\Directory\shell\DIYFolderColor\shell\09SortSiblings'; OwnerKey = 'HKCU:\Software\Classes\Directory\shell\DIYFolderColor' },
        @{ Key = 'HKCU:\Software\Classes\CLSID\{5D83B866-674B-49F8-A2BD-D62E5CB06316}'; OwnerKey = 'HKCU:\Software\Classes\CLSID\{5D83B866-674B-49F8-A2BD-D62E5CB06316}' },
        @{ Key = 'HKCU:\Software\Classes\CLSID\{E1466F0C-337F-4F0B-8EC3-EC4DC4A2D608}'; OwnerKey = 'HKCU:\Software\Classes\CLSID\{E1466F0C-337F-4F0B-8EC3-EC4DC4A2D608}' },
        @{ Key = 'HKCU:\Software\Classes\AppID\{3A416BD1-3814-4E51-8D1C-71A3036AF964}'; OwnerKey = 'HKCU:\Software\Classes\AppID\{3A416BD1-3814-4E51-8D1C-71A3036AF964}' }
    )
    foreach ($target in $legacyTargets) {
        if (!(Test-Path -LiteralPath $target.Key)) { continue }
        $targetOwner = (Get-ItemProperty -LiteralPath $target.OwnerKey -Name Owner -ErrorAction SilentlyContinue).Owner
        if ($targetOwner -ne $owner) { throw "旧排序入口不属于本工具，未删除：$($target.Key)" }
    }
    foreach ($target in $legacyTargets) {
        if ($ValidateOnly) { continue }
        if (Test-Path -LiteralPath $target.Key) { Remove-Item -LiteralPath $target.Key -Recurse -Force }
    }
}

$folderTypeIds = @(
    '{5c4f28b5-f869-4e84-8e60-f11db97c5cc7}', # Generic
    '{7d49d726-3c21-4f05-99aa-fdc2c9474656}', # Documents
    '{885a186e-a440-4ada-812b-db871b942259}', # Downloads
    '{b3690e58-e961-423b-b687-386ebfd83239}', # Pictures
    '{94d6ddcc-4a68-4175-a374-bd584a510b78}', # Music
    '{5fa96407-7e77-483c-ac93-691d05850de8}', # Videos
    '{CD0FC69B-71E2-46e5-9690-5BCD9F57AAB3}', # UserFiles
    '{B337FD00-9DD5-4635-A6D4-DA33FD102B7A}', # OtherUsers
    '{4F01EBC5-2385-41f2-A28E-2C5C91FB56E0}', # StorageProviderGeneric
    '{DD61BD66-70E8-48dd-9655-65C5E1AAC2D1}', # StorageProviderDocuments
    '{672ECD7E-AF04-4399-875C-0290845B6247}', # StorageProviderMusic
    '{71D642A9-F2B1-42cd-AD92-EB9300C7CC0A}', # StorageProviderPictures
    '{51294DA1-D7B1-485b-9E9A-17CFFE33E187}'  # StorageProviderVideos
)

$changes = [Collections.Generic.List[object]]::new()
$plannedUserFolderTypes = [Collections.Generic.List[object]]::new()
$knownOwnedUserFolderTypes = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
if (Test-Path -LiteralPath $statePath -PathType Leaf) {
    $preflightState = Get-Content -Raw -LiteralPath $statePath | ConvertFrom-Json
    if ($preflightState.Owner -eq $owner -and $preflightState.Status -eq 'Installed') {
        foreach ($entry in @($preflightState.UserFolderTypeKeys)) { [void]$knownOwnedUserFolderTypes.Add([string]$entry.Key) }
    }
}
foreach ($folderTypeId in $folderTypeIds) {
    $machineFolderType = Join-Path $machineFolderTypesRoot $folderTypeId
    $userFolderType = Join-Path $userFolderTypesRoot $folderTypeId
    $userFolderTypeNative = 'HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Explorer\FolderTypes\' + $folderTypeId
    if ((Test-Path -LiteralPath $userFolderType) -and !$knownOwnedUserFolderTypes.Contains($userFolderTypeNative)) {
        throw "检测到既有用户级 Explorer 模板，拒绝覆盖：$userFolderTypeNative"
    }
    $topViews = Join-Path $machineFolderType 'TopViews'
    if (!(Test-Path -LiteralPath $topViews -PathType Container)) { continue }
    $plannedUserFolderTypes.Add([pscustomobject]@{
        Id = $folderTypeId
        SourcePath = $machineFolderType
        TargetPath = $userFolderType
        Key = $userFolderTypeNative
    })
    foreach ($view in Get-ChildItem -LiteralPath $topViews) {
        $properties = Get-ItemProperty -LiteralPath $view.PSPath
        if ($null -eq $properties.ColumnList) { continue }
        $previous = [string]$properties.ColumnList
        $installed = Add-ColorColumn $previous
        if ($installed -eq $previous) { continue }
        $changes.Add([pscustomobject]@{
            Key = $userFolderTypeNative + '\TopViews\' + $view.PSChildName
            FolderTypeKey = $userFolderTypeNative
            Name = 'ColumnList'
            Previous = $previous
            Installed = $installed
        })
    }
}
if (!$changes.Count) { throw '没有找到可安全扩展的资源管理器文件夹视图模板。' }

if ($PlanOnly) {
    Write-Host "PASS：属性架构有效，将适配 $($changes.Count) 个 Explorer 视图模板；未修改任何系统状态。"
    exit 0
}

# Finish every read-only preflight check before requesting elevation. This prevents
# a malformed local schema from ever reaching the machine-wide registration path.
if (!(Test-Administrator)) {
    if ($NoElevation) { throw '注册“颜色”Shell 属性需要管理员权限。' }
    Write-Host '预检通过，即将请求管理员权限注册 Windows Shell“颜色”属性。'
    $hostExecutable = (Get-Process -Id $PID).Path
    $arguments = @(
        '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $PSCommandPath + '"'), '-NoElevation'
    )
    $process = Start-Process -FilePath $hostExecutable -Verb RunAs -ArgumentList $arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "资源管理器适配安装失败，退出码：$($process.ExitCode)" }
    exit 0
}

# Ownership must be known before any machine-wide property or template change.
Remove-LegacySortRegistration -ValidateOnly

New-Item -ItemType Directory -Path $programRoot, $stateRoot, $deployRoot -Force | Out-Null
$schemaHash = (Get-FileHash -LiteralPath $sourceSchema -Algorithm SHA256).Hash
$executableHash = (Get-FileHash -LiteralPath $sourceExecutable -Algorithm SHA256).Hash
Copy-Item -LiteralPath $sourceExecutable -Destination $deployedExecutable -Force
if ((Get-FileHash -LiteralPath $deployedExecutable -Algorithm SHA256).Hash -ne $executableHash) {
    throw '原生程序部署后哈希校验失败。'
}

if (Test-Path -LiteralPath $statePath -PathType Leaf) {
    $existingState = Get-Content -Raw -LiteralPath $statePath | ConvertFrom-Json
    if ($existingState.Owner -ne $owner -or $existingState.CanonicalName -ne $canonicalName) {
        throw "状态文件不属于本工具，拒绝覆盖：$statePath"
    }
    if ($existingState.Status -eq 'Installed') {
        foreach ($entry in @($existingState.UserFolderTypeKeys)) {
            $currentHash = Get-RegistryTreeHash ('Registry::' + $entry.Key)
            if ($currentHash -ne $entry.InstalledHash) {
                throw "用户级 Explorer 模板在安装后又被其他程序修改，拒绝覆盖：$($entry.Key)"
            }
        }
        foreach ($change in $existingState.Changes) {
            $current = (Get-ItemProperty -LiteralPath ('Registry::' + $change.Key) -Name $change.Name).$($change.Name)
            if ([string]$current -ne [string]$change.Installed) {
                throw "Explorer 模板在安装后又被其他程序修改，拒绝覆盖：$($change.Key)"
            }
        }
        Copy-Item -LiteralPath $sourceSchema -Destination $installedSchema -Force
        if ((Get-FileHash -LiteralPath $installedSchema -Algorithm SHA256).Hash -ne $schemaHash) {
            throw '属性架构升级后哈希校验失败。'
        }
        Assert-SchemaRegistration ([FolderColorPropertySchemaNative]::PSRegisterPropertySchema($installedSchema)) '重新注册颜色属性架构'
        Invoke-FreshSchemaVerification
        Remove-LegacySortRegistration
        foreach ($field in ([ordered]@{
            Version = 2
            SortCanonicalName = $sortCanonicalName
            SortPropertyId = $sortPropertyId
            SchemaPath = $installedSchema
            SchemaHash = $schemaHash
        }).GetEnumerator()) {
            Add-Member -InputObject $existingState -NotePropertyName $field.Key -NotePropertyValue $field.Value -Force
        }
        Write-Utf8Json -Value $existingState -Path $statePath
        Write-Host '资源管理器“颜色”排序/分组适配已经安装，已完成一致性校验。'
        exit 0
    }
    if ($existingState.Status -in @('Uninstalled', 'RolledBack')) {
        $archivedState = Join-Path $stateRoot ('ExplorerIntegration-state-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff') + '.json')
        Move-Item -LiteralPath $statePath -Destination $archivedState
    } else {
        throw "检测到未完成的安装状态（$($existingState.Status)），请先运行卸载资源管理器适配.cmd 进行恢复。"
    }
}

$state = [ordered]@{
    Owner = $owner
    Version = 2
    Status = 'Pending'
    CanonicalName = $canonicalName
    FormatId = $formatId
    PropertyId = $propertyId
    SortCanonicalName = $sortCanonicalName
    SortPropertyId = $sortPropertyId
    SchemaPath = $installedSchema
    SchemaHash = $schemaHash
    Changes = @($changes)
    UserFolderTypeKeys = @($plannedUserFolderTypes | ForEach-Object {
        [ordered]@{ Key = $_.Key; InstalledHash = $null }
    })
}
Write-Utf8Json -Value $state -Path $statePath

$schemaRegistrationAttempted = $false
$applied = [Collections.Generic.List[object]]::new()
$createdUserFolderTypes = [Collections.Generic.List[object]]::new()
try {
    Copy-Item -LiteralPath $sourceSchema -Destination $installedSchema -Force
    if ((Get-FileHash -LiteralPath $installedSchema -Algorithm SHA256).Hash -ne $schemaHash) {
        throw '属性架构部署后哈希校验失败。'
    }
    $schemaRegistrationAttempted = $true
    Assert-SchemaRegistration ([FolderColorPropertySchemaNative]::PSRegisterPropertySchema($installedSchema)) '注册颜色属性架构'
    Invoke-FreshSchemaVerification

    if (!(Test-Path -LiteralPath $userFolderTypesRoot -PathType Container)) {
        New-Item -Path $userFolderTypesRoot -Force | Out-Null
    }
    foreach ($folderType in $plannedUserFolderTypes) {
        Copy-RegistryTree -SourcePath $folderType.SourcePath -DestinationPath $folderType.TargetPath
        Set-ItemProperty -LiteralPath $folderType.TargetPath -Name $folderTypeOwnerValue -Value $owner
        $createdUserFolderTypes.Add($folderType)
    }

    foreach ($change in $changes) {
        $registryPath = 'Registry::' + $change.Key
        $current = (Get-ItemProperty -LiteralPath $registryPath -Name $change.Name).$($change.Name)
        if ([string]$current -ne [string]$change.Previous) {
            throw "Explorer 模板在安装期间发生变化，停止写入：$($change.Key)"
        }
        Set-ItemProperty -LiteralPath $registryPath -Name $change.Name -Value $change.Installed
        $applied.Add($change)
    }

    foreach ($entry in $state.UserFolderTypeKeys) {
        $entry.InstalledHash = Get-RegistryTreeHash ('Registry::' + $entry.Key)
        if ([string]::IsNullOrWhiteSpace([string]$entry.InstalledHash)) {
            throw "无法生成用户级 Explorer 模板哈希：$($entry.Key)"
        }
    }

    $state.Status = 'Installed'
    Write-Utf8Json -Value $state -Path $statePath
} catch {
    $failure = $_
    foreach ($change in $applied) {
        Set-ItemProperty -LiteralPath ('Registry::' + $change.Key) -Name $change.Name -Value $change.Previous -ErrorAction SilentlyContinue
    }
    for ($folderTypeIndex = $createdUserFolderTypes.Count - 1; $folderTypeIndex -ge 0; $folderTypeIndex--) {
        $folderType = $createdUserFolderTypes[$folderTypeIndex]
        if (!(Test-Path -LiteralPath $folderType.TargetPath -PathType Container)) { continue }
        $targetOwner = (Get-ItemProperty -LiteralPath $folderType.TargetPath -Name $folderTypeOwnerValue -ErrorAction SilentlyContinue).$folderTypeOwnerValue
        if ($targetOwner -eq $owner) {
            Remove-Item -LiteralPath $folderType.TargetPath -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    if ($schemaRegistrationAttempted) {
        [void][FolderColorPropertySchemaNative]::PSUnregisterPropertySchema($installedSchema)
    }
    if (Test-Path -LiteralPath $installedSchema -PathType Leaf) {
        Remove-Item -LiteralPath $installedSchema -Force -ErrorAction SilentlyContinue
    }
    $state.Status = 'RolledBack'
    Write-Utf8Json -Value $state -Path $statePath
    $errorDetails = @(
        'DIYWindows FolderColor Explorer integration installation failed.'
        'Time: ' + (Get-Date -Format 'yyyy-MM-dd HH:mm:ss.fff zzz')
        'Message: ' + $failure.Exception.Message
        'Category: ' + $failure.CategoryInfo.ToString()
        'ScriptStackTrace: ' + $failure.ScriptStackTrace
    ) -join [Environment]::NewLine
    [IO.File]::WriteAllText($errorLogPath, $errorDetails, [Text.UTF8Encoding]::new($false))
    throw $failure
}

# 新的原生属性已经完整注册后，才移除旧的独立排序菜单和 COM 入口。
Remove-LegacySortRegistration

[FolderColorExplorerRefreshNative]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
Write-Host '已安装 Explorer 原生“颜色”属性：'
Write-Host '  排序方式 → 颜色'
Write-Host '  分组依据 → 颜色'
Write-Host '  详细信息视图 → 颜色列'
Write-Warning 'Explorer 会缓存属性架构和 FolderTypes。安装器没有强制结束桌面进程；请在任务管理器中右键“Windows 资源管理器”并选择“重新启动”（仅关闭窗口不够）。'
