[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$sandbox = [IO.Path]::GetFullPath((Join-Path $projectRoot '.settings-test-sandbox'))
$expectedParent = [IO.Path]::GetFullPath($projectRoot)

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (!$Condition) { throw "设置测试断言失败：$Message" }
}

function Invoke-Core {
    param([string[]]$Arguments, [int]$ExpectedExitCode = 0)
    $start = [Diagnostics.ProcessStartInfo]::new($script:exe)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.Environment['FOLDERCOLOR_ERROR_STDERR'] = '1'
    $start.Environment['FOLDERCOLOR_SETTINGS_PATH'] = $script:settingsPath
    foreach ($argument in $Arguments) { [void]$start.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($start)
    $stdout = $process.StandardOutput.ReadToEnd()
    $stderr = $process.StandardError.ReadToEnd()
    $process.WaitForExit()
    if ($process.ExitCode -ne $ExpectedExitCode) {
        throw "命令退出码错误：$($Arguments -join ' | ')，实际=$($process.ExitCode)，预期=$ExpectedExitCode，错误=$stderr"
    }
    [pscustomobject]@{ Stdout = $stdout; Stderr = $stderr }
}

function Get-ManagedValue {
    param([string]$Folder, [string]$Key)
    $content = Get-Content -Raw -LiteralPath (Join-Path $Folder 'desktop.ini')
    ([regex]::Match($content, "(?m)^$([regex]::Escape($Key))=(.*)\r?$" )).Groups[1].Value.Trim()
}

Assert-True ([IO.Path]::GetDirectoryName($sandbox) -eq $expectedParent) '沙箱越过项目边界'
Assert-True (!(Test-Path -LiteralPath $sandbox)) "沙箱已存在：$sandbox"

[IO.Directory]::CreateDirectory($sandbox) | Out-Null
try {
    $runtime = Join-Path $sandbox 'runtime'
    [IO.Directory]::CreateDirectory($runtime) | Out-Null
    Copy-Item -LiteralPath (Join-Path $projectRoot 'bin\FolderColor.exe') -Destination $runtime
    Copy-Item -LiteralPath (Join-Path $projectRoot 'bin\icons') -Destination $runtime -Recurse
    $script:exe = Join-Path $runtime 'FolderColor.exe'
    $script:settingsPath = Join-Path $sandbox 'data\settings.ini'
    $previousSettingsOverride = $env:FOLDERCOLOR_SETTINGS_PATH
    $env:FOLDERCOLOR_SETTINGS_PATH = $script:settingsPath

    $defaults = (Invoke-Core @('settings-get')).Stdout | ConvertFrom-Json
    Assert-True ($defaults.schemaVersion -eq 1) '设置合同版本错误'
    Assert-True ($defaults.activePreset -eq 'classic') '默认方案错误'
    Assert-True (($defaults.colorOrder -join ',') -eq 'red,orange,yellow,green,blue,purple,gray') '默认排序错误'
    Assert-True (@($defaults.availablePresets).Count -eq 4) '预设方案数量错误'

    $parent = Join-Path $sandbox 'folders'
    $red = Join-Path $parent 'red-folder'
    $blue = Join-Path $parent 'blue-folder'
    [IO.Directory]::CreateDirectory($red) | Out-Null
    [IO.Directory]::CreateDirectory($blue) | Out-Null
    Invoke-Core @('apply', 'red', $red) | Out-Null
    Invoke-Core @('apply', 'blue', $blue) | Out-Null
    Assert-True ((Get-ManagedValue $red 'Prop3') -eq '19,7') '默认红色排序值错误'
    Assert-True ((Get-ManagedValue $blue 'Prop3') -eq '19,3') '默认蓝色排序值错误'

    $customOrder = 'blue,red,orange,yellow,green,purple,gray'
    $changed = (Invoke-Core @('settings-set-order', $customOrder)).Stdout | ConvertFrom-Json
    Assert-True (($changed.colorOrder -join ',') -eq $customOrder) '拖拽等价排序设置未保存'
    Invoke-Core @('migrate-children', $parent) | Out-Null
    Assert-True ((Get-ManagedValue $blue 'Prop3') -eq '19,7') '蓝色没有迁移到第一顺序'
    Assert-True ((Get-ManagedValue $red 'Prop3') -eq '19,6') '红色没有迁移到第二顺序'

    $pastel = (Invoke-Core @('settings-set-preset', 'pastel')).Stdout | ConvertFrom-Json
    Assert-True ($pastel.activePreset -eq 'pastel') '方案切换未保存'
    $currentBlue = (Get-FileHash -LiteralPath (Join-Path $runtime 'icons\current\blue.ico') -Algorithm SHA256).Hash
    $legacyBlue = (Get-FileHash -LiteralPath (Join-Path $runtime 'icons\blue.ico') -Algorithm SHA256).Hash
    $pastelBlue = (Get-FileHash -LiteralPath (Join-Path $runtime 'icons\presets\pastel\blue.ico') -Algorithm SHA256).Hash
    Assert-True ($currentBlue -eq $pastelBlue -and $legacyBlue -eq $pastelBlue) '稳定图标别名未切换到 pastel'

    $importText = (& (Join-Path $projectRoot 'Import-ColorPreset.ps1') -PresetId 'my-custom' -SourceDirectory (Join-Path $runtime 'icons\presets\dark') -Executable $script:exe -Activate | Out-String).Trim()
    $imported = $importText | ConvertFrom-Json
    Assert-True ($imported.presetId -eq 'my-custom' -and $imported.activated) '自定义预设导入器未返回稳定 JSON'
    Assert-True (@($imported.files).Count -eq 7) '自定义预设导入器未校验 7 个图标'
    $custom = (Invoke-Core @('settings-get')).Stdout | ConvertFrom-Json
    Assert-True ($custom.activePreset -eq 'my-custom') '未来 GUI 导入的自定义方案无法选择'
    Assert-True (@($custom.availablePresets) -contains 'my-custom') '自定义方案没有进入可用列表'

    Invoke-Core @('settings-set-colors', 'blue') | Out-Null
    $disabledFolder = Join-Path $parent 'disabled-red'
    [IO.Directory]::CreateDirectory($disabledFolder) | Out-Null
    $disabled = Invoke-Core @('apply', 'red', $disabledFolder) 1
    Assert-True ($disabled.Stderr.Contains('已在设置中关闭')) '单色开关没有阻止已禁用颜色'

    Invoke-Core @('settings-set-feature', 'master', '0') | Out-Null
    $masterFolder = Join-Path $parent 'master-off'
    [IO.Directory]::CreateDirectory($masterFolder) | Out-Null
    Assert-True ((Invoke-Core @('apply', 'blue', $masterFolder) 1).Stderr.Contains('功能已在设置中关闭')) '总开关无效'
    Invoke-Core @('restore', $red) | Out-Null
    Assert-True (!(Test-Path -LiteralPath (Join-Path $red 'desktop.ini'))) '总开关关闭后无法安全恢复'

    Invoke-Core @('settings-set-feature', 'master', '1') | Out-Null
    Invoke-Core @('settings-set-colors', 'blue,green') | Out-Null
    Invoke-Core @('settings-set-feature', 'explorerMetadata', '0') | Out-Null
    $metadataFolder = Join-Path $parent 'metadata-off'
    [IO.Directory]::CreateDirectory($metadataFolder) | Out-Null
    Invoke-Core @('apply', 'green', $metadataFolder) | Out-Null
    Assert-True ((Get-ManagedValue $metadataFolder 'Prop2') -eq '') 'Explorer 元数据关闭后仍写入颜色属性'
    Assert-True ((Get-ManagedValue $metadataFolder 'Prop3') -eq '') 'Explorer 元数据关闭后仍写入排序属性'
    Invoke-Core @('settings-set-feature', 'explorerMetadata', '1') | Out-Null
    Invoke-Core @('migrate-children', $parent) | Out-Null
    Assert-True ((Get-ManagedValue $metadataFolder 'Prop2') -eq '31,~DIY-FolderColor-04-Green') '重新开启后没有同步颜色属性'
    Assert-True ((Get-ManagedValue $metadataFolder 'Prop3') -eq '19,3') '重新开启后没有同步自定义排序值'

    Write-Host 'PASS：配置 JSON 合同、四套预设、自定义方案导入接口、颜色开关和总开关。'
    Write-Host 'PASS：拖拽等价排序写入隐藏 SortRank，并可流式同步已有文件夹。'
} finally {
    if ($null -eq $previousSettingsOverride) {
        Remove-Item Env:FOLDERCOLOR_SETTINGS_PATH -ErrorAction SilentlyContinue
    } else {
        $env:FOLDERCOLOR_SETTINGS_PATH = $previousSettingsOverride
    }
    if ([IO.Directory]::Exists($sandbox)) {
        $root = Get-Item -Force -LiteralPath $sandbox
        if ($root.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw '沙箱根目录是重解析点，拒绝清理' }
        $items = @(Get-ChildItem -LiteralPath $sandbox -Recurse -Force)
        $links = @($items | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint })
        if ($links.Count) { throw "沙箱存在重解析点：$($links.FullName -join ', ')" }
        foreach ($item in @($items | Sort-Object { $_.FullName.Length } -Descending)) {
            $clean = $item.Attributes -band (-bnot ([IO.FileAttributes]::ReadOnly -bor [IO.FileAttributes]::System -bor [IO.FileAttributes]::Hidden))
            [IO.File]::SetAttributes($item.FullName, $clean)
        }
        [IO.Directory]::Delete($sandbox, $true)
    }
}
