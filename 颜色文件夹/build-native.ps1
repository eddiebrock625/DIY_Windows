[CmdletBinding()]
param(
    [ValidateSet('x64', 'arm64')]
    [string]$Architecture = 'x64'
)

$ErrorActionPreference = 'Stop'

$sourceRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$sourceFile = Join-Path $sourceRoot 'native\FolderColor.cpp'
$resourceFile = Join-Path $sourceRoot 'native\FolderColor.rc'
$buildRoot = Join-Path $sourceRoot "build\native-$Architecture"
$outputRoot = if ($Architecture -eq 'x64') { Join-Path $sourceRoot 'bin' } else { Join-Path $sourceRoot "bin\$Architecture" }
$outputFile = Join-Path $outputRoot 'FolderColor.exe'
$resourceOutput = Join-Path $buildRoot 'FolderColor.res'
$externalManifest = "$outputFile.manifest"
$sourceIcons = Join-Path $sourceRoot 'icons'
$outputIcons = Join-Path $outputRoot 'icons'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'

foreach ($required in @($sourceFile, $resourceFile)) {
    if (!(Test-Path -LiteralPath $required -PathType Leaf)) {
        throw "缺少原生源文件：$required"
    }
}
if (!(Test-Path -LiteralPath $vswhere -PathType Leaf)) {
    throw "找不到 Visual Studio Installer：$vswhere"
}

$requiredComponent = if ($Architecture -eq 'x64') {
    'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'
} else {
    'Microsoft.VisualStudio.Component.VC.Tools.ARM64'
}
$visualStudio = & $vswhere -latest -products * -requires $requiredComponent -property installationPath
if (!$visualStudio) {
    throw "没有找到包含 $Architecture C++ 工具链的 Visual Studio（缺少组件 $requiredComponent）。"
}

$devShellModule = Join-Path $visualStudio 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll'
if (!(Test-Path -LiteralPath $devShellModule -PathType Leaf)) {
    throw "找不到 Visual Studio 开发环境模块：$devShellModule"
}

Import-Module $devShellModule
$targetArchitecture = if ($Architecture -eq 'x64') { 'amd64' } else { 'arm64' }
Enter-VsDevShell -VsInstallPath $visualStudio -SkipAutomaticLocation -DevCmdArguments "-arch=$targetArchitecture -host_arch=amd64" | Out-Null

New-Item -ItemType Directory -Path $buildRoot, $outputRoot, $outputIcons -Force | Out-Null

Push-Location (Join-Path $sourceRoot 'native')
try {
    & rc.exe /nologo /c65001 /fo $resourceOutput $resourceFile
    if ($LASTEXITCODE -ne 0) { throw "资源编译失败，退出码：$LASTEXITCODE" }
} finally {
    Pop-Location
}

$compileArguments = @(
    '/nologo',
    '/utf-8',
    '/std:c++20',
    '/O2',
    '/GL',
    '/MT',
    '/EHsc',
    '/permissive-',
    '/W4',
    '/WX',
    '/sdl',
    '/Brepro',
    '/D_WIN32_WINNT=0x0A00',
    '/guard:cf',
    "/Fo:$buildRoot\",
    "/Fd:$buildRoot\FolderColor.pdb",
    "/Fe:$outputFile",
    $sourceFile,
    $resourceOutput,
    '/link',
    '/SUBSYSTEM:WINDOWS',
    '/MANIFEST:NO',
    '/LTCG',
    '/OPT:REF',
    '/OPT:ICF',
    '/DYNAMICBASE',
    '/NXCOMPAT',
    '/HIGHENTROPYVA',
    '/RELEASE',
    '/Brepro',
    '/VERSION:1.0'
)
if ($Architecture -eq 'x64') { $compileArguments += '/CETCOMPAT' }

& cl.exe @compileArguments
if ($LASTEXITCODE -ne 0) {
    throw "原生程序编译失败，退出码：$LASTEXITCODE"
}
if (!(Test-Path -LiteralPath $outputFile -PathType Leaf)) {
    throw "编译结束但未生成：$outputFile"
}
$headers = (& dumpbin.exe /headers $outputFile | Out-String)
$requiredMitigations = @('Dynamic base', 'NX compatible', 'Control Flow Guard')
if ($Architecture -eq 'x64') { $requiredMitigations += @('High Entropy Virtual Addresses', 'CET compatible') }
foreach ($mitigation in $requiredMitigations) {
    if (!$headers.Contains($mitigation)) { throw "发布二进制缺少安全缓解：$mitigation" }
}
if (Test-Path -LiteralPath $externalManifest -PathType Leaf) {
    Remove-Item -LiteralPath $externalManifest -Force
}

foreach ($color in @('red', 'orange', 'yellow', 'green', 'blue', 'purple', 'gray')) {
    $icon = Join-Path $sourceIcons "$color.ico"
    if (!(Test-Path -LiteralPath $icon -PathType Leaf)) {
        throw "缺少图标资源：$icon"
    }
    Copy-Item -LiteralPath $icon -Destination (Join-Path $outputIcons "$color.ico") -Force
}
foreach ($directory in @('current', 'presets')) {
    $sourceDirectory = Join-Path $sourceIcons $directory
    if (!(Test-Path -LiteralPath $sourceDirectory -PathType Container)) { throw "缺少图标目录：$sourceDirectory" }
    Copy-Item -LiteralPath $sourceDirectory -Destination $outputIcons -Recurse -Force
}

$hash = Get-FileHash -LiteralPath $outputFile -Algorithm SHA256
Write-Host "原生程序已生成：$outputFile ($Architecture)"
Write-Host "SHA-256：$($hash.Hash)"
Write-Host "安全缓解：$($requiredMitigations -join ', ')"
