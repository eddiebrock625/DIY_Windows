[CmdletBinding()]
param(
    [switch]$IncludeRegistryOverlay,
    [switch]$IncludeLegacySurrogate,
    [switch]$IncludeMemory,
    [switch]$IncludeRelease
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $MyInvocation.MyCommand.Path

$tests = [Collections.Generic.List[string]]::new()
$tests.Add((Join-Path $projectRoot 'tests\Test-ProductContract.ps1'))
$tests.Add((Join-Path $projectRoot 'tests\Test-ExplorerContract.ps1'))
$tests.Add((Join-Path $projectRoot 'tests\Test-Native.ps1'))
$tests.Add((Join-Path $projectRoot 'tests\Test-Settings.ps1'))
if ($IncludeRegistryOverlay) {
    $tests.Add((Join-Path $projectRoot 'tests\Test-RegistryOverlay.ps1'))
}
if ($IncludeLegacySurrogate) {
    $tests.Add((Join-Path $projectRoot 'tests\Test-SurrogateActivation.ps1'))
}
if ($IncludeMemory) {
    $tests.Add((Join-Path $projectRoot 'tests\Test-Memory.ps1'))
}
if ($IncludeRelease) {
    $tests.Add((Join-Path $projectRoot 'tests\Test-Release.ps1'))
}

$started = Get-Date
foreach ($test in $tests) {
    if (!(Test-Path -LiteralPath $test -PathType Leaf)) { throw "缺少测试：$test" }
    Write-Host "`n=== $([IO.Path]::GetFileName($test)) ===" -ForegroundColor Cyan
    & $test
}

$elapsed = (Get-Date) - $started
Write-Host "`n全部 $($tests.Count) 组测试通过，用时 $([Math]::Round($elapsed.TotalSeconds, 2)) 秒。" -ForegroundColor Green
