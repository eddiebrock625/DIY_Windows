[CmdletBinding()]
param(
    [ValidateSet('x64', 'arm64')]
    [string]$Architecture = 'x64',
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$contract = Get-Content -Raw -LiteralPath (Join-Path $projectRoot 'config\product-contract.json') | ConvertFrom-Json
$version = [string]$contract.productVersion
if ($version -notmatch '^\d+\.\d+\.\d+([-.][0-9A-Za-z.-]+)?$') { throw "产品版本不合法：$version" }

if (!$SkipBuild) { & (Join-Path $projectRoot 'build-native.ps1') -Architecture $Architecture }
$binaryRoot = if ($Architecture -eq 'x64') { Join-Path $projectRoot 'bin' } else { Join-Path $projectRoot "bin\$Architecture" }
$executable = Join-Path $binaryRoot 'FolderColor.exe'
if (!(Test-Path -LiteralPath $executable -PathType Leaf)) { throw "缺少 $Architecture 程序：$executable" }

$versionJson = (& $executable version | Out-String).Trim() | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $versionJson.version -ne $version -or $versionJson.architecture -ne $Architecture) {
    throw "二进制版本或架构不一致：$($versionJson | ConvertTo-Json -Compress)"
}

$timestamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$releaseName = "FolderColor-$version-win-$Architecture-$timestamp"
$distRoot = Join-Path $projectRoot 'dist'
$releaseRoot = Join-Path $distRoot $releaseName
$zipPath = Join-Path $distRoot ($releaseName + '.zip')
if ((Test-Path -LiteralPath $releaseRoot) -or (Test-Path -LiteralPath $zipPath)) { throw "发布目标已存在：$releaseName" }

$releaseBin = Join-Path $releaseRoot 'bin'
$releaseIcons = Join-Path $releaseBin 'icons'
$releaseSchema = Join-Path $releaseRoot 'schema'
$releaseDocs = Join-Path $releaseRoot 'docs'
New-Item -ItemType Directory -Path $releaseBin, $releaseIcons, $releaseSchema, $releaseDocs -Force | Out-Null

Copy-Item -LiteralPath $executable -Destination (Join-Path $releaseBin 'FolderColor.exe')
foreach ($color in $contract.colors) {
    Copy-Item -LiteralPath (Join-Path $binaryRoot "icons\$($color.key).ico") -Destination (Join-Path $releaseIcons "$($color.key).ico")
}
Copy-Item -LiteralPath (Join-Path $binaryRoot 'icons\current') -Destination $releaseIcons -Recurse
Copy-Item -LiteralPath (Join-Path $binaryRoot 'icons\presets') -Destination $releaseIcons -Recurse
Copy-Item -LiteralPath (Join-Path $projectRoot 'schema\FolderColor.propdesc') -Destination $releaseSchema

foreach ($file in @(
    '安装右键菜单.cmd', '卸载右键菜单.cmd', '环境诊断.cmd',
    '安装右键菜单.ps1', '卸载右键菜单.ps1', 'Update-ContextMenu.ps1', 'Import-ColorPreset.ps1',
    'Install-ExplorerIntegration.ps1', 'Uninstall-ExplorerIntegration.ps1',
    'Verify-ExplorerPropertySchema.ps1', 'README.md'
)) {
    Copy-Item -LiteralPath (Join-Path $projectRoot $file) -Destination $releaseRoot
}
foreach ($file in @('USER_GUIDE.md', 'SUPPORT_MATRIX.md', 'PRIVACY.md', 'GUI_INTEGRATION.md')) {
    Copy-Item -LiteralPath (Join-Path $projectRoot "docs\$file") -Destination $releaseDocs
}

$signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $releaseBin 'FolderColor.exe')
$manifest = [ordered]@{
    SchemaVersion = 1
    ProductId = $contract.productId
    ProductVersion = $version
    Architecture = $Architecture
    CreatedAt = (Get-Date).ToUniversalTime().ToString('o')
    SignatureStatus = [string]$signature.Status
    MinimumWindowsBuild = 10240
}
[IO.File]::WriteAllText(
    (Join-Path $releaseRoot 'release-manifest.json'),
    ($manifest | ConvertTo-Json -Depth 5),
    [Text.UTF8Encoding]::new($false))

$hashLines = Get-ChildItem -LiteralPath $releaseRoot -Recurse -File | Sort-Object FullName | ForEach-Object {
    $relative = $_.FullName.Substring($releaseRoot.Length + 1).Replace('\', '/')
    '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash, $relative
}
[IO.File]::WriteAllLines((Join-Path $releaseRoot 'SHA256SUMS.txt'), $hashLines, [Text.UTF8Encoding]::new($false))

Compress-Archive -LiteralPath $releaseRoot -DestinationPath $zipPath -CompressionLevel Optimal
$zipHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash
Write-Host "发布包：$zipPath"
Write-Host "SHA-256：$zipHash"
if ($signature.Status -ne 'Valid') { Write-Warning '此包未使用受信任的商业代码签名证书，只能作为签名前发布候选。' }
