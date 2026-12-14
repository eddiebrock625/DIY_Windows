[CmdletBinding()]
param([switch]$DoNotRestoreLegacy)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$owner = 'DIYWindows.FolderColor'
$keys = @(
    'HKCU:\Software\Classes\CLSID\{5D83B866-674B-49F8-A2BD-D62E5CB06316}',
    'HKCU:\Software\Classes\CLSID\{E1466F0C-337F-4F0B-8EC3-EC4DC4A2D608}',
    'HKCU:\Software\Classes\AppID\{3A416BD1-3814-4E51-8D1C-71A3036AF964}'
)

foreach ($key in $keys) {
    if (!(Test-Path -LiteralPath $key)) { continue }
    $existingOwner = (Get-ItemProperty -LiteralPath $key -Name Owner -ErrorAction SilentlyContinue).Owner
    if ($existingOwner -ne $owner) { throw "Registry key is not owned by this tool: $key" }
}
foreach ($key in $keys) {
    if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key -Recurse -Force }
}

if (!$DoNotRestoreLegacy) {
    & pwsh.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $root '安装右键菜单.ps1') -SkipIsolatedSort
    if ($LASTEXITCODE -ne 0) { throw "Legacy menu restoration failed: $LASTEXITCODE" }
}

Write-Host 'Removed isolated COM registration. Versioned DLL files are retained until no surrogate holds them.'
