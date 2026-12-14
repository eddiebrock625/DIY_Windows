[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$sourceRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$workspaceRoot = Split-Path -Parent $sourceRoot
$sourceScript = Join-Path $sourceRoot 'RecycleHotCorner.ahk'
$sourceRuntime = Join-Path $workspaceRoot 'autohotkey\v2\AutoHotkey64.exe'
$deployRoot = Join-Path $env:LOCALAPPDATA 'DIYWindows\RecycleHotCorner'
$deployRuntimeDirectory = Join-Path $deployRoot 'runtime'
$deployScript = Join-Path $deployRoot 'RecycleHotCorner.ahk'
$deployRuntime = Join-Path $deployRuntimeDirectory 'AutoHotkey64.exe'
$taskName = 'DIYWindows.RecycleHotCorner'
$ownerMarker = 'Owner: DIYWindows.RecycleHotCorner'
$currentUser = [Security.Principal.WindowsIdentity]::GetCurrent().Name

foreach ($required in @($sourceScript, $sourceRuntime)) {
    if (!(Test-Path -LiteralPath $required -PathType Leaf)) {
        throw "缺少必需文件：$required"
    }
}

$existingTask = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
if ($existingTask -and $existingTask.Description -notlike "$ownerMarker*") {
    throw "同名计划任务不属于本工具，拒绝覆盖：$taskName"
}

$taskBackupXml = $null
if ($existingTask) {
    $backupRoot = Join-Path $deployRoot 'task-backups'
    New-Item -ItemType Directory -Path $backupRoot -Force | Out-Null
    $taskBackupXml = Export-ScheduledTask -TaskName $taskName
    $backupFile = Join-Path $backupRoot ('before-install-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff') + '-' + [guid]::NewGuid().ToString('N') + '.xml')
    [IO.File]::WriteAllText($backupFile, $taskBackupXml, [Text.UTF8Encoding]::new($false))
}

$stageRoot = Join-Path $deployRoot ('.staging-' + [guid]::NewGuid().ToString('N'))
$stageRuntimeDirectory = Join-Path $stageRoot 'runtime'
$stageScript = Join-Path $stageRoot 'RecycleHotCorner.ahk'
$stageRuntime = Join-Path $stageRuntimeDirectory 'AutoHotkey64.exe'
New-Item -ItemType Directory -Path $stageRuntimeDirectory -Force | Out-Null
Copy-Item -LiteralPath $sourceScript -Destination $stageScript
Copy-Item -LiteralPath $sourceRuntime -Destination $stageRuntime

$deploymentBackup = $null
$hadDeployScript = Test-Path -LiteralPath $deployScript -PathType Leaf
$hadDeployRuntime = Test-Path -LiteralPath $deployRuntime -PathType Leaf

try {
    if ($existingTask) {
        Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
    }

    if ($hadDeployScript -or $hadDeployRuntime) {
        $deploymentBackup = Join-Path $deployRoot ('deployment-backup-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff') + '-' + [guid]::NewGuid().ToString('N'))
        $deploymentBackupRuntime = Join-Path $deploymentBackup 'runtime'
        New-Item -ItemType Directory -Path $deploymentBackupRuntime -Force | Out-Null
        if ($hadDeployScript) { Copy-Item -LiteralPath $deployScript -Destination (Join-Path $deploymentBackup 'RecycleHotCorner.ahk') }
        if ($hadDeployRuntime) { Copy-Item -LiteralPath $deployRuntime -Destination (Join-Path $deploymentBackupRuntime 'AutoHotkey64.exe') }
    }

    New-Item -ItemType Directory -Path $deployRuntimeDirectory -Force | Out-Null
    Copy-Item -LiteralPath $stageScript -Destination $deployScript -Force
    Copy-Item -LiteralPath $stageRuntime -Destination $deployRuntime -Force

    $action = New-ScheduledTaskAction `
        -Execute $deployRuntime `
        -Argument ('"' + $deployScript + '"') `
        -WorkingDirectory $deployRoot
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $currentUser
    $principal = New-ScheduledTaskPrincipal -UserId $currentUser -LogonType Interactive -RunLevel Limited
    $settings = New-ScheduledTaskSettingsSet `
        -AllowStartIfOnBatteries `
        -DontStopIfGoingOnBatteries `
        -StartWhenAvailable `
        -ExecutionTimeLimit ([TimeSpan]::Zero) `
        -RestartCount 255 `
        -RestartInterval ([TimeSpan]::FromMinutes(1)) `
        -MultipleInstances IgnoreNew `
        -Priority 6
    $description = "$ownerMarker`n当前用户登录时启动；异常退出后每分钟重启，最多 255 次。"
    $task = New-ScheduledTask -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Description $description
    Register-ScheduledTask -TaskName $taskName -InputObject $task -Force | Out-Null
} catch {
    $installError = $_
    if ($taskBackupXml) {
        Register-ScheduledTask -TaskName $taskName -Xml $taskBackupXml -Force | Out-Null
    } else {
        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue
    }

    if ($deploymentBackup) {
        $backupScript = Join-Path $deploymentBackup 'RecycleHotCorner.ahk'
        $backupRuntime = Join-Path $deploymentBackup 'runtime\AutoHotkey64.exe'
        if (Test-Path -LiteralPath $backupScript -PathType Leaf) { Copy-Item -LiteralPath $backupScript -Destination $deployScript -Force }
        if (Test-Path -LiteralPath $backupRuntime -PathType Leaf) { Copy-Item -LiteralPath $backupRuntime -Destination $deployRuntime -Force }
    } else {
        if (!$hadDeployScript -and (Test-Path -LiteralPath $deployScript -PathType Leaf)) { Remove-Item -LiteralPath $deployScript -Force }
        if (!$hadDeployRuntime -and (Test-Path -LiteralPath $deployRuntime -PathType Leaf)) { Remove-Item -LiteralPath $deployRuntime -Force }
    }
    throw $installError
} finally {
    if (Test-Path -LiteralPath $stageScript -PathType Leaf) { Remove-Item -LiteralPath $stageScript -Force }
    if (Test-Path -LiteralPath $stageRuntime -PathType Leaf) { Remove-Item -LiteralPath $stageRuntime -Force }
    if ((Test-Path -LiteralPath $stageRuntimeDirectory -PathType Container) -and @(Get-ChildItem -Force -LiteralPath $stageRuntimeDirectory).Count -eq 0) {
        Remove-Item -LiteralPath $stageRuntimeDirectory -Force
    }
    if ((Test-Path -LiteralPath $stageRoot -PathType Container) -and @(Get-ChildItem -Force -LiteralPath $stageRoot).Count -eq 0) {
        Remove-Item -LiteralPath $stageRoot -Force
    }
}

# 停止仅属于本工具的旧源码/部署实例，避免两个热角同时工作。
$scriptPaths = @([IO.Path]::GetFullPath($sourceScript), [IO.Path]::GetFullPath($deployScript))
$runtimePaths = @([IO.Path]::GetFullPath($sourceRuntime), [IO.Path]::GetFullPath($deployRuntime))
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

Start-ScheduledTask -TaskName $taskName

Write-Host '回收站热角自启动已安装并已请求启动。'
Write-Host "计划任务：$taskName"
Write-Host '通知区域图标已禁用；异常退出后由任务计划程序自动重启。'
