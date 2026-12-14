[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$taskName = 'DIYWindows.RecycleHotCorner'
$task = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue

if ($task) {
    Start-ScheduledTask -TaskName $taskName
    Write-Host '已请求启动回收站热角。'
    exit 0
}

$sourceRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$runtime = Join-Path (Split-Path -Parent $sourceRoot) 'autohotkey\v2\AutoHotkey64.exe'
$script = Join-Path $sourceRoot 'RecycleHotCorner.ahk'
foreach ($required in @($runtime, $script)) {
    if (!(Test-Path -LiteralPath $required -PathType Leaf)) { throw "缺少文件：$required" }
}
Start-Process -FilePath $runtime -ArgumentList @($script) -WindowStyle Hidden
Write-Host '计划任务尚未安装；已临时启动本次会话。'
