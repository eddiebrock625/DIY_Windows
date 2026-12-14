[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$taskName = 'DIYWindows.RecycleHotCorner'
$ownerMarker = 'Owner: DIYWindows.RecycleHotCorner'
$deployRoot = Join-Path $env:LOCALAPPDATA 'DIYWindows\RecycleHotCorner'
$task = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue

if ($task) {
    if ($task.Description -notlike "$ownerMarker*") {
        throw "同名计划任务不属于本工具，拒绝删除：$taskName"
    }
    $backupRoot = Join-Path $deployRoot 'task-backups'
    New-Item -ItemType Directory -Path $backupRoot -Force | Out-Null
    $xml = Export-ScheduledTask -TaskName $taskName
    $backupFile = Join-Path $backupRoot ('before-uninstall-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff') + '-' + [guid]::NewGuid().ToString('N') + '.xml')
    [IO.File]::WriteAllText($backupFile, $xml, [Text.UTF8Encoding]::new($false))
    Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
    Unregister-ScheduledTask -TaskName $taskName -Confirm:$false
}

& (Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) '停止回收站热角.ps1')
Write-Host '回收站热角自启动已卸载；部署文件和错误日志已保留。'
