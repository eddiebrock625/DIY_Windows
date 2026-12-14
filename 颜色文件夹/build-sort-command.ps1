[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$source = Join-Path $root 'native\FolderColorSortCommand.cpp'
$definition = Join-Path $root 'native\FolderColorSortCommand.def'
$testSource = Join-Path $root 'tests\SortCommandTest.cpp'
$buildRoot = Join-Path $root 'build\sort-command'
$outputRoot = Join-Path $root 'bin'
$dll = Join-Path $outputRoot 'FolderColorSortCommand.dll'
$testExe = Join-Path $buildRoot 'SortCommandTest.exe'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'

foreach ($required in @($source, $definition, $testSource, $vswhere)) {
    if (!(Test-Path -LiteralPath $required -PathType Leaf)) {
        throw "缺少构建文件：$required"
    }
}

$visualStudio = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$visualStudio) { throw '没有找到 Visual Studio x64 C++ 工具链。' }
$devShellModule = Join-Path $visualStudio 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll'
if (!(Test-Path -LiteralPath $devShellModule -PathType Leaf)) { throw "缺少开发环境模块：$devShellModule" }

Import-Module $devShellModule
Enter-VsDevShell -VsInstallPath $visualStudio -SkipAutomaticLocation -DevCmdArguments '-arch=amd64 -host_arch=amd64' | Out-Null
New-Item -ItemType Directory -Path $buildRoot, $outputRoot -Force | Out-Null

$common = @(
    '/nologo', '/utf-8', '/std:c++20', '/O2', '/GL', '/MT', '/EHsc', '/permissive-', '/W4', '/WX',
    '/D_WIN32_WINNT=0x0A00', '/guard:cf'
)

& cl.exe @common '/LD' "/Fo:$buildRoot\FolderColorSortCommand.obj" "/Fd:$buildRoot\FolderColorSortCommand.pdb" "/Fe:$dll" $source $definition '/link' '/DLL' '/MANIFEST:EMBED' '/LTCG' '/OPT:REF' '/OPT:ICF' '/DYNAMICBASE' '/NXCOMPAT' '/HIGHENTROPYVA' '/CETCOMPAT'
if ($LASTEXITCODE -ne 0) { throw "隔离排序 DLL 编译失败，退出码：$LASTEXITCODE" }
if (!(Test-Path -LiteralPath $dll -PathType Leaf)) { throw "编译结束但未生成：$dll" }

& cl.exe @common "/Fo:$buildRoot\SortCommandTest.obj" "/Fd:$buildRoot\SortCommandTest.pdb" "/Fe:$testExe" $testSource '/link' '/SUBSYSTEM:CONSOLE' '/MANIFEST:EMBED' '/LTCG' '/OPT:REF' '/OPT:ICF' '/DYNAMICBASE' '/NXCOMPAT' '/HIGHENTROPYVA' '/CETCOMPAT'
if ($LASTEXITCODE -ne 0) { throw "DLL 测试宿主编译失败，退出码：$LASTEXITCODE" }
if (!(Test-Path -LiteralPath $testExe -PathType Leaf)) { throw "编译结束但未生成：$testExe" }

$dllHash = Get-FileHash -LiteralPath $dll -Algorithm SHA256
Write-Host "隔离排序 DLL：$dll"
Write-Host "测试宿主：$testExe"
Write-Host "DLL SHA-256：$($dllHash.Hash)"
