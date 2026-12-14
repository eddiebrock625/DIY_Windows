param(
    [string]$Executable = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target\x86_64-pc-windows-msvc\release\diy-desktop-engine.exe'),
    [string]$Config = (Join-Path (Split-Path -Parent $PSScriptRoot) 'config\default.json'),
    [ValidateRange(5, 300)]
    [int]$DurationSeconds = 30,
    [ValidateRange(0, 30)]
    [int]$WarmupSeconds = 3,
    [ValidateRange(100, 5000)]
    [int]$SampleIntervalMs = 250
)

$ErrorActionPreference = 'Stop'
$executablePath = (Resolve-Path -LiteralPath $Executable -ErrorAction Stop).Path
$configPath = (Resolve-Path -LiteralPath $Config -ErrorAction Stop).Path
$durationMs = $DurationSeconds * 1000
if ($WarmupSeconds -ge $DurationSeconds) {
    throw 'WarmupSeconds must be smaller than DurationSeconds.'
}

$process = Start-Process -FilePath $executablePath `
    -ArgumentList @('smoke', '--config', "`"$configPath`"", '--duration-ms', $durationMs) `
    -PassThru -WindowStyle Hidden
$samples = New-Object System.Collections.Generic.List[object]
$deadline = [DateTime]::UtcNow.AddSeconds($DurationSeconds + 15)
$exitCode = $null

try {
    while (-not $process.HasExited) {
        if ([DateTime]::UtcNow -gt $deadline) {
            Stop-Process -Id $process.Id -ErrorAction Stop
            throw "Memory smoke test exceeded its $($DurationSeconds + 15)-second deadline."
        }
        $process.Refresh()
        $samples.Add([pscustomobject]@{
            elapsedMs = [int](([DateTime]::UtcNow - $process.StartTime.ToUniversalTime()).TotalMilliseconds)
            workingSetBytes = [int64]$process.WorkingSet64
            privateBytes = [int64]$process.PrivateMemorySize64
            handleCount = [int]$process.HandleCount
        })
        Start-Sleep -Milliseconds $SampleIntervalMs
    }
    $process.WaitForExit()
    $exitCode = $process.ExitCode
}
finally {
    $process.Dispose()
}

if ($samples.Count -eq 0) {
    throw 'The engine exited before a memory sample could be collected.'
}

$steadySamples = @($samples | Where-Object { $_.elapsedMs -ge ($WarmupSeconds * 1000) })
if ($steadySamples.Count -eq 0) {
    throw 'No steady-state samples were collected after warmup.'
}
$working = @($steadySamples | ForEach-Object { $_.workingSetBytes })
$private = @($steadySamples | ForEach-Object { $_.privateBytes })
$handles = @($steadySamples | ForEach-Object { $_.handleCount })
$result = [ordered]@{
    executable = $executablePath
    durationSeconds = $DurationSeconds
    warmupSeconds = $WarmupSeconds
    sampleCount = $samples.Count
    steadySampleCount = $steadySamples.Count
    exitCode = $exitCode
    workingSetBytes = [ordered]@{
        first = $working[0]
        last = $working[-1]
        minimum = ($working | Measure-Object -Minimum).Minimum
        maximum = ($working | Measure-Object -Maximum).Maximum
        growth = $working[-1] - $working[0]
    }
    privateBytes = [ordered]@{
        first = $private[0]
        last = $private[-1]
        minimum = ($private | Measure-Object -Minimum).Minimum
        maximum = ($private | Measure-Object -Maximum).Maximum
        growth = $private[-1] - $private[0]
    }
    handles = [ordered]@{
        first = $handles[0]
        last = $handles[-1]
        maximum = ($handles | Measure-Object -Maximum).Maximum
        growth = $handles[-1] - $handles[0]
    }
}
$result | ConvertTo-Json -Depth 5
