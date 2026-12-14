[CmdletBinding()]
param(
    [int]$FolderCount = 2000,
    [int]$PeakWorkingSetLimitMiB = 64
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$exe = Join-Path $projectRoot 'bin\FolderColor.exe'
$sandbox = [IO.Path]::GetFullPath((Join-Path $projectRoot '.memory-test-sandbox'))
$expectedParent = [IO.Path]::GetFullPath($projectRoot)

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (!$Condition) { throw "内存测试断言失败：$Message" }
}

function Invoke-MeasuredFolderColor {
    param([string[]]$Arguments, [int]$ExpectedExitCode = 0)
    $start = [Diagnostics.ProcessStartInfo]::new($exe)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.Environment['FOLDERCOLOR_ERROR_STDERR'] = '1'
    $start.Environment['FOLDERCOLOR_SETTINGS_PATH'] = (Join-Path $sandbox 'settings.ini')
    foreach ($argument in $Arguments) { [void]$start.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($start)
    $peak = 0L
    do {
        try {
            $process.Refresh()
            $peak = [Math]::Max($peak, $process.WorkingSet64)
        } catch [InvalidOperationException] {
            # 进程可能在 Refresh 与采样之间退出；保留已经观测到的峰值。
        }
    } while (!$process.WaitForExit(5))
    if ($process.ExitCode -ne $ExpectedExitCode) {
        throw "命令退出码错误：$($Arguments -join ' | ')，实际=$($process.ExitCode)，预期=$ExpectedExitCode"
    }
    [pscustomobject]@{ PeakBytes = $peak }
}

Assert-True (Test-Path -LiteralPath $exe -PathType Leaf) "缺少程序：$exe"
Assert-True ([IO.Path]::GetDirectoryName($sandbox) -eq $expectedParent) '测试沙箱越过项目边界'
Assert-True (!(Test-Path -LiteralPath $sandbox)) "测试沙箱已存在：$sandbox"
Assert-True ($FolderCount -ge 100 -and $FolderCount -le 10000) 'FolderCount 必须为 100..10000'

[IO.Directory]::CreateDirectory($sandbox) | Out-Null
try {
    $migrationRoot = Join-Path $sandbox 'streaming-migration'
    [IO.Directory]::CreateDirectory($migrationRoot) | Out-Null
    for ($index = 0; $index -lt $FolderCount; $index++) {
        [IO.Directory]::CreateDirectory((Join-Path $migrationRoot ('folder-{0:D5}' -f $index))) | Out-Null
    }
    $migration = Invoke-MeasuredFolderColor @('migrate-children', $migrationRoot)

    $largeIniFolder = Join-Path $sandbox 'large-ini'
    [IO.Directory]::CreateDirectory($largeIniFolder) | Out-Null
    $largeIni = Join-Path $largeIniFolder 'desktop.ini'
    $payload = [Text.Encoding]::ASCII.GetBytes("[Custom]`r`nValue=" + ('x' * (3 * 1024 * 1024)))
    [IO.File]::WriteAllBytes($largeIni, $payload)
    $apply = Invoke-MeasuredFolderColor @('apply', 'blue', $largeIniFolder)
    $restore = Invoke-MeasuredFolderColor @('restore', $largeIniFolder)
    Assert-True ([Linq.Enumerable]::SequenceEqual([byte[]][IO.File]::ReadAllBytes($largeIni), [byte[]]$payload)) '大 INI 恢复后字节不一致'
    Assert-True (([IO.File]::GetAttributes($largeIniFolder) -band [IO.FileAttributes]::ReadOnly) -eq 0) '大 INI 恢复后目录只读标志未还原'

    $oversizeFolder = Join-Path $sandbox 'oversize-ini'
    [IO.Directory]::CreateDirectory($oversizeFolder) | Out-Null
    $oversizeIni = Join-Path $oversizeFolder 'desktop.ini'
    [IO.File]::WriteAllBytes($oversizeIni, [byte[]]::new(4 * 1024 * 1024 + 1))
    $beforeHash = (Get-FileHash -LiteralPath $oversizeIni -Algorithm SHA256).Hash
    $rejected = Invoke-MeasuredFolderColor @('apply', 'red', $oversizeFolder) 1
    $afterHash = (Get-FileHash -LiteralPath $oversizeIni -Algorithm SHA256).Hash
    Assert-True ($beforeHash -eq $afterHash) '超限 INI 被意外修改'

    $measurements = [ordered]@{
        StreamingMigrationMiB = [Math]::Round($migration.PeakBytes / 1MB, 2)
        LargeIniApplyMiB = [Math]::Round($apply.PeakBytes / 1MB, 2)
        LargeIniRestoreMiB = [Math]::Round($restore.PeakBytes / 1MB, 2)
        OversizeRejectMiB = [Math]::Round($rejected.PeakBytes / 1MB, 2)
    }
    $peakMiB = ($measurements.Values | Measure-Object -Maximum).Maximum
    Assert-True ($peakMiB -le $PeakWorkingSetLimitMiB) "峰值工作集 $peakMiB MiB 超过门禁 $PeakWorkingSetLimitMiB MiB"
    [pscustomobject]$measurements | Format-List
    Write-Host "PASS：$FolderCount 个子目录按常量内存流式迁移；3 MiB 配置可恢复；超过 4 MiB 安全拒绝。"
    Write-Host "PASS：全部场景峰值工作集不超过 $PeakWorkingSetLimitMiB MiB。"
} finally {
    if ([IO.Directory]::Exists($sandbox)) {
        $root = Get-Item -Force -LiteralPath $sandbox
        if ($root.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw '沙箱根目录是重解析点，拒绝清理' }
        $links = @(Get-ChildItem -LiteralPath $sandbox -Recurse -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint })
        if ($links.Count) { throw "沙箱内存在重解析点，拒绝递归清理：$($links.FullName -join ', ')" }
        foreach ($item in @(Get-ChildItem -LiteralPath $sandbox -Recurse -Force | Sort-Object { $_.FullName.Length } -Descending)) {
            $cleanAttributes = $item.Attributes -band (-bnot (
                [IO.FileAttributes]::ReadOnly -bor [IO.FileAttributes]::System -bor [IO.FileAttributes]::Hidden))
            [IO.File]::SetAttributes($item.FullName, $cleanAttributes)
        }
        [IO.Directory]::Delete($sandbox, $true)
    }
}
