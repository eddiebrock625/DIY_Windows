[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$taskName = 'DIYWindows.RecycleHotCorner'
$task = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
if ($task) {
    Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
}

$sourceRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$workspaceRoot = Split-Path -Parent $sourceRoot
$deployRoot = Join-Path $env:LOCALAPPDATA 'DIYWindows\RecycleHotCorner'
$scriptPaths = @(
    [IO.Path]::GetFullPath((Join-Path $sourceRoot 'RecycleHotCorner.ahk')),
    [IO.Path]::GetFullPath((Join-Path $deployRoot 'RecycleHotCorner.ahk'))
)
$runtimePaths = @(
    [IO.Path]::GetFullPath((Join-Path $workspaceRoot 'autohotkey\v2\AutoHotkey64.exe')),
    [IO.Path]::GetFullPath((Join-Path $deployRoot 'runtime\AutoHotkey64.exe'))
)

$processes = Get-CimInstance Win32_Process -Filter "Name = 'AutoHotkey64.exe'" -ErrorAction SilentlyContinue
foreach ($process in $processes) {
    if (!$process.ExecutablePath -or !$process.CommandLine) { continue }
    $processRuntime = [IO.Path]::GetFullPath($process.ExecutablePath)
    $matchesRuntime = $runtimePaths -contains $processRuntime
    $matchesScript = @($scriptPaths | Where-Object { $process.CommandLine.IndexOf($_, [StringComparison]::OrdinalIgnoreCase) -ge 0 }).Count -gt 0
    if ($matchesRuntime -and $matchesScript) {
        Stop-Process -Id $process.ProcessId -Force -ErrorAction Stop
    }
}
Write-Host '回收站热角已停止；自启动注册仍保留。'
