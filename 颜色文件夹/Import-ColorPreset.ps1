[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^[a-z][a-z0-9-]{0,31}$')]
    [string]$PresetId,

    [Parameter(Mandatory = $true)]
    [string]$SourceDirectory,

    [string]$Executable = (Join-Path $env:LOCALAPPDATA 'DIYWindows\FolderColor\FolderColor.exe'),
    [switch]$Activate
)

$ErrorActionPreference = 'Stop'
$colors = @('red', 'orange', 'yellow', 'green', 'blue', 'purple', 'gray')
$maximumIconBytes = 4MB

function Assert-PlainDirectory {
    param([string]$Path, [string]$Description)
    if (!(Test-Path -LiteralPath $Path -PathType Container)) { throw "$Description不存在：$Path" }
    $item = Get-Item -Force -LiteralPath $Path
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "$Description不能是重解析点：$Path" }
    $item.FullName
}

if (!(Test-Path -LiteralPath $Executable -PathType Leaf)) { throw "缺少原生核心：$Executable" }
$executableItem = Get-Item -Force -LiteralPath $Executable
if ($executableItem.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "原生核心不能是重解析点：$Executable" }

$sourceRoot = Assert-PlainDirectory -Path $SourceDirectory -Description '预设源目录'
$runtimeRoot = Assert-PlainDirectory -Path (Split-Path -Parent $executableItem.FullName) -Description '运行目录'
$iconRoot = Join-Path $runtimeRoot 'icons'
$presetRoot = Join-Path $iconRoot 'presets'
foreach ($directory in @($iconRoot, $presetRoot)) {
    if (!(Test-Path -LiteralPath $directory)) { New-Item -ItemType Directory -Path $directory -Force | Out-Null }
    [void](Assert-PlainDirectory -Path $directory -Description '预设存储目录')
}

$sourceFiles = [Collections.Generic.List[object]]::new()
foreach ($color in $colors) {
    $path = Join-Path $sourceRoot "$color.ico"
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "预设缺少 $color.ico：$path" }
    $item = Get-Item -Force -LiteralPath $path
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "图标不能是重解析点：$path" }
    if ($item.Length -le 0 -or $item.Length -gt $maximumIconBytes) { throw "图标大小必须在 1 字节至 4 MiB 之间：$path" }
    $sourceFiles.Add([pscustomobject]@{ Color = $color; Path = $item.FullName; Hash = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash })
}

$target = Join-Path $presetRoot $PresetId
if (Test-Path -LiteralPath $target) { throw "预设标识已存在，请使用新标识避免覆盖：$PresetId" }
$stage = Join-Path $presetRoot ('.import-' + [guid]::NewGuid().ToString('N'))
$committed = $false

try {
    New-Item -ItemType Directory -Path $stage | Out-Null
    [void](Assert-PlainDirectory -Path $stage -Description '预设导入暂存目录')
    foreach ($source in $sourceFiles) {
        $destination = Join-Path $stage "$($source.Color).ico"
        Copy-Item -LiteralPath $source.Path -Destination $destination
        $destinationHash = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash
        if ($destinationHash -ne $source.Hash) { throw "图标复制校验失败：$($source.Color).ico" }
    }
    Move-Item -LiteralPath $stage -Destination $target
    $committed = $true
} finally {
    if (!$committed -and (Test-Path -LiteralPath $stage -PathType Container)) {
        $stageItem = Get-Item -Force -LiteralPath $stage
        $expectedPrefix = [IO.Path]::GetFullPath($presetRoot).TrimEnd('\') + '\'
        if (!($stageItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -and
            $stageItem.FullName.StartsWith($expectedPrefix, [StringComparison]::OrdinalIgnoreCase)) {
            Remove-Item -LiteralPath $stageItem.FullName -Recurse -Force
        }
    }
}

$settingsText = $null
if ($Activate) {
    $settingsText = (& $Executable settings-set-preset $PresetId | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($settingsText)) {
        throw "预设已导入但激活失败：$PresetId"
    }
}

$result = [ordered]@{
    schemaVersion = 1
    presetId = $PresetId
    presetDirectory = $target
    activated = [bool]$Activate
    files = @($sourceFiles | ForEach-Object { [ordered]@{ color = $_.Color; sha256 = $_.Hash } })
}
if ($settingsText) { $result.settings = $settingsText | ConvertFrom-Json }
$result | ConvertTo-Json -Depth 6 -Compress
