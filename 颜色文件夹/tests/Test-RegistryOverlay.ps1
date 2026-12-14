[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$installerPath = Join-Path $projectRoot 'Install-ExplorerIntegration.ps1'

$tokens = $null
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($installerPath, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw "安装器语法错误：$($errors.Message -join '; ')" }
foreach ($name in @('ConvertTo-HexString', 'Copy-RegistryTree', 'Get-RegistryTreeHash')) {
    $node = $ast.Find({
        param($candidate)
        $candidate -is [Management.Automation.Language.FunctionDefinitionAst] -and $candidate.Name -eq $name
    }, $true)
    if (!$node) { throw "找不到安装器函数：$name" }
    . ([scriptblock]::Create($node.Extent.Text))
}

$testId = [guid]::NewGuid().ToString('N')
$testsRoot = 'HKCU:\Software\DIYWindows\FolderColorTests'
$testRoot = Join-Path $testsRoot $testId
$source = Join-Path $testRoot 'Source'
$target = Join-Path $testRoot 'Target'
$expectedNativePath = 'HKEY_CURRENT_USER\Software\DIYWindows\FolderColorTests\' + $testId

try {
    New-Item -Path $source -Force | Out-Null
    Set-ItemProperty -LiteralPath $testRoot -Name TestOwner -Value $testId
    $sourceRelativePath = $source.Substring(6)
    $sourceKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey(
        $sourceRelativePath,
        [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree)
    try {
        $sourceKey.SetValue('Text', '颜色', [Microsoft.Win32.RegistryValueKind]::String)
        $sourceKey.SetValue('Dword', [int]7, [Microsoft.Win32.RegistryValueKind]::DWord)
        $sourceKey.SetValue('Multi', [string[]]@('A', 'B'), [Microsoft.Win32.RegistryValueKind]::MultiString)
    } finally {
        $sourceKey.Dispose()
    }
    New-Item -Path (Join-Path $source 'Child') -Force | Out-Null
    Set-ItemProperty -LiteralPath (Join-Path $source 'Child') -Name ColumnList -Value 'prop:0System.ItemNameDisplay'

    Copy-RegistryTree -SourcePath $source -DestinationPath $target
    $sourceHash = Get-RegistryTreeHash $source
    $targetHash = Get-RegistryTreeHash $target
    if ($sourceHash -ne $targetHash) {
        throw "注册表树复制哈希不一致：$sourceHash / $targetHash"
    }
    Write-Host "PASS：用户级注册表树复制与 SHA-256 往返一致：$sourceHash"

    $machineTemplate = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FolderTypes\{5c4f28b5-f869-4e84-8e60-f11db97c5cc7}'
    $machineClone = Join-Path $testRoot 'MachineClone'
    Copy-RegistryTree -SourcePath $machineTemplate -DestinationPath $machineClone
    $machineHash = Get-RegistryTreeHash $machineTemplate
    $cloneHash = Get-RegistryTreeHash $machineClone
    if ($machineHash -ne $cloneHash) {
        throw "真实 Explorer 模板复制哈希不一致：$machineHash / $cloneHash"
    }
    Write-Host "PASS：Windows“常规项目”模板的全部键和值类型复制一致：$machineHash"
} finally {
    if (Test-Path -LiteralPath $testRoot -PathType Container) {
        $actualNativePath = (Get-Item -LiteralPath $testRoot).Name
        $actualOwner = (Get-ItemProperty -LiteralPath $testRoot -Name TestOwner -ErrorAction Stop).TestOwner
        if ($actualNativePath -ne $expectedNativePath -or $actualOwner -ne $testId) {
            throw "临时测试键边界验证失败，未删除：$actualNativePath"
        }
        Remove-Item -LiteralPath $testRoot -Recurse -Force
        Write-Host "PASS：已删除隔离临时测试键：$actualNativePath"
    }
}
