[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$contractPath = Join-Path $projectRoot 'config\product-contract.json'
$sourcePath = Join-Path $projectRoot 'native\FolderColor.cpp'
$schemaPath = Join-Path $projectRoot 'schema\FolderColor.propdesc'
$installerPath = Join-Path $projectRoot '安装右键菜单.ps1'
$menuUpdaterPath = Join-Path $projectRoot 'Update-ContextMenu.ps1'
$presetImporterPath = Join-Path $projectRoot 'Import-ColorPreset.ps1'

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (!$Condition) { throw "产品契约断言失败：$Message" }
}

foreach ($required in @($contractPath, $sourcePath, $schemaPath, $installerPath, $menuUpdaterPath, $presetImporterPath)) {
    Assert-True (Test-Path -LiteralPath $required -PathType Leaf) "缺少文件：$required"
}

$contract = Get-Content -Raw -LiteralPath $contractPath | ConvertFrom-Json
$source = Get-Content -Raw -LiteralPath $sourcePath
$installer = (Get-Content -Raw -LiteralPath $installerPath) + (Get-Content -Raw -LiteralPath $menuUpdaterPath)
[xml]$schema = Get-Content -Raw -LiteralPath $schemaPath
$properties = @($schema.schema.propertyDescriptionList.propertyDescription)
$property = @($properties | Where-Object { $_.name -eq $contract.property.canonicalName })[0]
$sortRankProperty = @($properties | Where-Object { $_.name -eq $contract.sortRankProperty.canonicalName })[0]

Assert-True ([int]$contract.contractVersion -eq 1) '不支持的契约版本'
Assert-True ($contract.productId -eq 'DIYWindows.FolderColor') '产品标识发生不兼容变化'
Assert-True ($contract.property.canonicalName -eq [string]$property.name) '属性规范名称不一致'
Assert-True ($contract.property.formatId -eq [string]$property.formatID) '属性 FMTID 不一致'
Assert-True ([int]$contract.property.propertyId -eq [int]$property.propID) '属性 PID 不一致'
Assert-True ($contract.property.valueType -eq [string]$property.typeInfo.type) '属性类型不一致'
Assert-True ($contract.sortRankProperty.formatId -eq [string]$sortRankProperty.formatID) '排序属性 FMTID 不一致'
Assert-True ([int]$contract.sortRankProperty.propertyId -eq [int]$sortRankProperty.propID) '排序属性 PID 不一致'
Assert-True ($contract.sortRankProperty.valueType -eq [string]$sortRankProperty.typeInfo.type) '排序属性类型不一致'
Assert-True ([string]$sortRankProperty.displayInfo.numberFormat.formatAs -eq 'General') '数值排序属性必须使用 Windows 支持的 General 格式'
Assert-True ($source.Contains('constexpr wchar_t kMetadataFormatVersion[] = L"' + [string]$contract.metadataFormatVersion + '"')) 'C++ 元数据格式版本与产品契约不一致'
Assert-True ($source.Contains('WriteIni(ini, kMarkerSection, L"FormatVersion", kMetadataFormatVersion)')) 'C++ 未使用契约元数据版本'
Assert-True ($installer.Contains("if (`$settings.features.contextMenu)")) '总开关关闭后右键菜单必须仍保留恢复入口'
Assert-True ($installer.Contains("文件夹颜色（已关闭）")) '右键菜单缺少总开关关闭状态'
Assert-True ((Get-Content -Raw -LiteralPath (Join-Path $projectRoot 'Install-ExplorerIntegration.ps1')).Contains('SortCanonicalName = $sortCanonicalName')) 'Explorer 升级路径未记录排序属性状态'

$colors = @($contract.colors)
Assert-True ($colors.Count -eq 7) '当前产品必须提供 7 个内置颜色'
Assert-True (@($colors.key | Sort-Object -Unique).Count -eq $colors.Count) '颜色 key 重复'
Assert-True (@($colors.sortToken | Sort-Object -Unique).Count -eq $colors.Count) '颜色排序令牌重复'

$schemaEnums = @($property.displayInfo.enumeratedList.enum)
Assert-True ($schemaEnums.Count -eq $colors.Count) '属性架构颜色数量不一致'
for ($index = 0; $index -lt $colors.Count; $index++) {
    $color = $colors[$index]
    $schemaColor = $schemaEnums[$index]
    Assert-True ($color.key -match '^[a-z][a-z0-9-]*$') "颜色 key 非法：$($color.key)"
    Assert-True ($schemaColor.value -eq $color.sortToken) "属性架构排序令牌不一致：$($color.key)"
    Assert-True ($schemaColor.text -eq $color.label) "属性架构标签不一致：$($color.key)"
    Assert-True ($source.Contains('{L"' + $color.key + '", L"' + $color.label + '", L"' + $color.sortToken + '"}')) "C++ 颜色定义不一致：$($color.key)"
    Assert-True ($installer.Contains("$($color.key) = '$($color.label)'")) "右键菜单颜色定义不一致：$($color.key)"
    Assert-True (Test-Path -LiteralPath (Join-Path $projectRoot "icons\$($color.key).ico") -PathType Leaf) "缺少 ICO：$($color.key)"
    Assert-True (Test-Path -LiteralPath (Join-Path $projectRoot "icons\$($color.key).png") -PathType Leaf) "缺少 PNG：$($color.key)"
}

$parseFailures = [Collections.Generic.List[string]]::new()
foreach ($script in Get-ChildItem -LiteralPath $projectRoot -Recurse -Filter '*.ps1' -File | Where-Object {
    $_.FullName -notlike "$(Join-Path $projectRoot 'build')*"
}) {
    $tokens = $null
    $errors = $null
    [void][Management.Automation.Language.Parser]::ParseFile($script.FullName, [ref]$tokens, [ref]$errors)
    foreach ($parseError in @($errors)) {
        $parseFailures.Add("$($script.FullName):$($parseError.Extent.StartLineNumber) $($parseError.Message)")
    }
}
Assert-True ($parseFailures.Count -eq 0) ("PowerShell 语法错误：" + ($parseFailures -join '; '))

Write-Host 'PASS：产品标识、元数据版本、属性架构、7 色定义、菜单和图标资源保持一致。'
Write-Host 'PASS：产品 PowerShell 脚本均可通过语法解析。'
