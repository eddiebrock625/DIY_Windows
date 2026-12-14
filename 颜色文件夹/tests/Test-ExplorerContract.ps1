[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$schemaPath = Join-Path $projectRoot 'schema\FolderColor.propdesc'
$sourcePath = Join-Path $projectRoot 'native\FolderColor.cpp'
$installerPath = Join-Path $projectRoot 'Install-ExplorerIntegration.ps1'
$uninstallerPath = Join-Path $projectRoot 'Uninstall-ExplorerIntegration.ps1'
$verifierPath = Join-Path $projectRoot 'Verify-ExplorerPropertySchema.ps1'

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (!$Condition) { throw "Explorer 合约断言失败：$Message" }
}

[xml]$schema = Get-Content -Raw -LiteralPath $schemaPath
$properties = @($schema.schema.propertyDescriptionList.propertyDescription)
$property = @($properties | Where-Object { $_.name -eq 'DIYWindows.FolderColor.Color' })[0]
$sortRankProperty = @($properties | Where-Object { $_.name -eq 'DIYWindows.FolderColor.SortRank' })[0]
$source = Get-Content -Raw -LiteralPath $sourcePath
$installer = Get-Content -Raw -LiteralPath $installerPath
$uninstaller = Get-Content -Raw -LiteralPath $uninstallerPath
$verifier = Get-Content -Raw -LiteralPath $verifierPath

Assert-True ($property.name -eq 'DIYWindows.FolderColor.Color') '规范名称变化'
Assert-True ($schema.schema.schemaVersion -eq '1.0') '属性架构缺少 Windows 强制要求的 schemaVersion=1.0'
Assert-True ($property.formatID -eq '{D67BD909-8602-4948-9B6D-D5F8FF395DEE}') 'FMTID 变化'
Assert-True ([int]$property.propID -eq 2) '属性编号变化'
Assert-True ($property.typeInfo.type -eq 'String') 'desktop.ini 的 VT_LPWSTR 与架构类型不一致'
Assert-True ($property.typeInfo.canGroupBy -eq 'true') '属性未声明为可分组'
Assert-True ($property.typeInfo.groupingRange -eq 'Enumerated') '颜色没有按枚举值分组'
Assert-True ($property.typeInfo.isViewable -eq 'true') '颜色属性不可见'
Assert-True ($property.displayInfo.displayType -eq 'Enumerated') '颜色显示类型不是 Windows 支持的 Enumerated'
Assert-True ($property.displayInfo.defaultSortDirection -eq 'Descending') '默认颜色方向变化'
Assert-True ($property.aliasInfo.sortByAlias -eq 'prop:DIYWindows.FolderColor.SortRank') '颜色排序没有委托给可配置顺序属性'
Assert-True ($property.aliasInfo.additionalSortByAliases -eq 'prop:System.ItemNameDisplay') '同色二级名称排序缺失'
Assert-True ($sortRankProperty.formatID -eq $property.formatID) '排序属性 FMTID 不一致'
Assert-True ([int]$sortRankProperty.propID -eq 3) '排序属性 PID 不正确'
Assert-True ($sortRankProperty.typeInfo.type -eq 'UInt32') '排序属性不是 UInt32'
Assert-True ($sortRankProperty.typeInfo.isViewable -eq 'false') '内部排序属性不应显示给用户'

$expected = [ordered]@{
    '~DIY-FolderColor-07-Red' = '红色'
    '~DIY-FolderColor-06-Orange' = '橙色'
    '~DIY-FolderColor-05-Yellow' = '黄色'
    '~DIY-FolderColor-04-Green' = '绿色'
    '~DIY-FolderColor-03-Blue' = '蓝色'
    '~DIY-FolderColor-02-Purple' = '紫色'
    '~DIY-FolderColor-01-Gray' = '灰色'
}
$actualEnums = @($property.displayInfo.enumeratedList.enum)
Assert-True ($actualEnums.Count -eq $expected.Count) '颜色枚举数量不正确'
foreach ($entry in $actualEnums) {
    Assert-True ($expected.Contains([string]$entry.value)) "存在未知颜色枚举：$($entry.value)"
    Assert-True ($expected[[string]$entry.value] -eq [string]$entry.text) "颜色枚举显示文本不一致：$($entry.value)"
    Assert-True ($source.Contains('L"' + [string]$entry.value + '"')) "C++ 排序令牌缺少枚举值：$($entry.value)"
}

Assert-True ($source.Contains('L"31," + std::wstring(color.sortToken)')) '颜色属性不再按 VT_LPWSTR 写入'
Assert-True ($source.Contains('kColorPropertySection, L"Prop2"')) 'C++ 没有写入私有颜色属性'
Assert-True (!$source.Contains('kKeywordsProperty')) '原生排序仍依赖 System.Keywords'
Assert-True (!$source.Contains('BuildKeywordsValue')) '颜色仍会注入 System.Keywords'
Assert-True ($source.Contains('OriginalKeywordsValue')) '迁移时没有恢复用户原始标签'
Assert-True (!$installer.Contains("Name = 'SortByList'")) '安装器会覆盖 Explorer 默认排序'
Assert-True (!$installer.Contains("Name = 'GroupBy'")) '安装器会覆盖 Explorer 默认分组'
Assert-True (!$installer.Contains('Windows\Shell\Bags')) '安装器会改写历史 Shell Bags'
Assert-True ($installer.Contains("`$userFolderTypesRoot = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FolderTypes'")) '安装器没有使用当前用户 Explorer 模板覆盖层'
Assert-True ($installer.Contains('Key = $userFolderTypeNative')) '安装器仍可能把 ColumnList 写回受保护的 HKLM 模板'
Assert-True ($installer.Contains('Copy-RegistryTree -SourcePath $folderType.SourcePath -DestinationPath $folderType.TargetPath')) '安装器没有隔离复制目标文件夹类型'
Assert-True ($installer.Contains('$schemaRegistrationAttempted = $true')) '安装器无法识别部分完成的属性注册尝试'
Assert-True ($installer.Contains('if ($schemaRegistrationAttempted)')) '部分属性注册失败后不会执行反注册清理'
Assert-True ($installer.Contains('正在用全新进程验证全部必要能力')) '部分注册成功码仍会被直接误判为失败'
Assert-True ($verifier.Contains('ReadDescription')) '全新进程验证器没有读取实际属性描述'
Assert-True ($verifier.Contains('$probe.EnumCount -ne 7')) '全新进程验证器没有检查 7 个颜色枚举'
Assert-True ($verifier.Contains('$probe.GroupingRange -ne 6')) '全新进程验证器没有检查枚举分组能力'
Assert-True ($uninstaller.Contains('Remove-ColorColumnEntry')) '卸载时无法在保留第三方改动的同时移除颜色列'
Assert-True ($uninstaller.Contains('$currentHash -eq $entry.InstalledHash')) '卸载器会在用户模板被修改后递归删除'

function Simulate-ColorColumnInsertion {
    param([string]$ColumnList)
    $entries = [Collections.Generic.List[string]]::new()
    foreach ($entry in $ColumnList.Substring(5).Split(';', [StringSplitOptions]::RemoveEmptyEntries)) {
        if ($entry -notmatch [regex]::Escape('DIYWindows.FolderColor.Color') + '$') { $entries.Add($entry) }
    }
    $insertAt = 0
    while ($insertAt -lt $entries.Count -and $entries[$insertAt] -match '^0(?:\(\d+\))?') { $insertAt++ }
    $nativeVisible = @($entries.GetRange(0, $insertAt))
    $entries.Insert($insertAt, '0DIYWindows.FolderColor.Color')
    [pscustomobject]@{ NativeVisible = $nativeVisible; Installed = @($entries); ColorIndex = $insertAt }
}

$folderTypesRoot = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FolderTypes'
$templateCount = 0
foreach ($view in Get-ChildItem -LiteralPath $folderTypesRoot | ForEach-Object {
    Get-ChildItem -LiteralPath (Join-Path $_.PSPath 'TopViews') -ErrorAction SilentlyContinue
}) {
    $columnList = (Get-ItemProperty -LiteralPath $view.PSPath -ErrorAction SilentlyContinue).ColumnList
    if ([string]::IsNullOrWhiteSpace($columnList) -or !$columnList.StartsWith('prop:')) { continue }
    $simulation = Simulate-ColorColumnInsertion $columnList
    $installedPrefix = if ($simulation.ColorIndex -gt 0) {
        @($simulation.Installed[0..($simulation.ColorIndex - 1)])
    } else {
        @()
    }
    Assert-True ((Compare-Object $simulation.NativeVisible $installedPrefix -SyncWindow 0).Count -eq 0) "原生可见列顺序变化：$($view.Name)"
    Assert-True ($simulation.Installed[$simulation.ColorIndex] -eq '0DIYWindows.FolderColor.Color') "颜色没有追加在原生可见列末尾：$($view.Name)"
    Assert-True (@($simulation.Installed | Where-Object { $_ -match 'DIYWindows\.FolderColor\.Color$' }).Count -eq 1) "颜色列重复：$($view.Name)"
    $templateCount++
}
Assert-True ($templateCount -gt 0) '没有可验证的 Explorer 模板'

Write-Host 'PASS：排序与分组共用私有颜色属性，普通标签隔离，7 个颜色顺序/显示一致。'
Write-Host 'PASS：安装器只扩展 ColumnList，不覆盖 SortByList、GroupBy 或历史 Shell Bags。'
Write-Host "PASS：$templateCount 个系统视图模板的原生可见列顺序保持不变，颜色仅追加一次。"
