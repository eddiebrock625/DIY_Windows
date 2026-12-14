param(
    [ValidateSet('x64', 'x86', 'arm64')]
    [string]$Architecture = 'x64'
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$targets = @{
    x64   = 'x86_64-pc-windows-msvc'
    x86   = 'i686-pc-windows-msvc'
    arm64 = 'aarch64-pc-windows-msvc'
}
$target = $targets[$Architecture]

$installedTargets = @(& rustup target list --installed)
if ($LASTEXITCODE -ne 0 -or $installedTargets -notcontains $target) {
    throw "Rust target '$target' is not installed. Run: rustup target add $target"
}

$vsCandidates = @(
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Community\Common7\Tools\VsDevCmd.bat",
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Professional\Common7\Tools\VsDevCmd.bat",
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Enterprise\Common7\Tools\VsDevCmd.bat",
    "${env:ProgramFiles(x86)}\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat"
)
$vsDevCmd = $vsCandidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (-not $vsDevCmd) {
    throw 'Visual Studio 2022 C++ Build Tools and a Windows SDK are required.'
}

$vsArch = if ($Architecture -eq 'x86') { 'x86' } elseif ($Architecture -eq 'arm64') { 'arm64' } else { 'amd64' }
$environmentLines = & cmd.exe /d /c "call `"$vsDevCmd`" -no_logo -arch=$vsArch -host_arch=amd64 && set"
if ($LASTEXITCODE -ne 0) {
    throw 'Could not initialize the Visual Studio build environment.'
}
foreach ($line in $environmentLines) {
    $separator = $line.IndexOf('=')
    if ($separator -gt 0) {
        [Environment]::SetEnvironmentVariable($line.Substring(0, $separator), $line.Substring($separator + 1), 'Process')
    }
}

$vcLibraryArch = if ($Architecture -eq 'x64') { 'x64' } elseif ($Architecture -eq 'x86') { 'x86' } else { 'arm64' }
$linkerArch = if ($Architecture -eq 'x64') { 'x64' } elseif ($Architecture -eq 'x86') { 'x86' } else { 'arm64' }
$crtLibrary = Join-Path $env:VCToolsInstallDir "lib\$vcLibraryArch\libcmt.lib"
$targetLinker = Join-Path $env:VCToolsInstallDir "bin\Hostx64\$linkerArch\link.exe"
if (-not (Test-Path -LiteralPath $crtLibrary -PathType Leaf) -or -not (Test-Path -LiteralPath $targetLinker -PathType Leaf)) {
    throw "Visual Studio MSVC tools for '$Architecture' are not installed. Missing '$crtLibrary' or '$targetLinker'."
}
$linkerVariable = "CARGO_TARGET_$($target.ToUpperInvariant().Replace('-', '_'))_LINKER"
[Environment]::SetEnvironmentVariable($linkerVariable, $targetLinker, 'Process')

Push-Location $projectRoot
try {
    & cargo build --release --locked --target $target
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo build failed with exit code $LASTEXITCODE."
    }

    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    $packageName = "diy-desktop-engine-$Architecture-$stamp"
    $packageDir = Join-Path $projectRoot "dist\$packageName"
    New-Item -ItemType Directory -Path $packageDir -ErrorAction Stop | Out-Null

    Copy-Item -LiteralPath (Join-Path $projectRoot "target\$target\release\diy-desktop-engine.exe") -Destination $packageDir
    Copy-Item -LiteralPath (Join-Path $projectRoot 'config\default.json') -Destination (Join-Path $packageDir 'config.json')
    Copy-Item -LiteralPath (Join-Path $projectRoot 'plugins') -Destination $packageDir -Recurse
    Copy-Item -LiteralPath (Join-Path $projectRoot 'examples') -Destination $packageDir -Recurse
    Copy-Item -LiteralPath (Join-Path $projectRoot 'docs') -Destination $packageDir -Recurse
    Copy-Item -LiteralPath (Join-Path $projectRoot 'README.md') -Destination $packageDir

    $metadata = (& cargo metadata --offline --locked --no-deps --format-version 1 | ConvertFrom-Json)
    if ($LASTEXITCODE -ne 0) {
        throw 'Could not read Cargo package metadata.'
    }
    $buildInfo = [ordered]@{
        product = 'DIY Desktop Engine'
        version = $metadata.packages[0].version
        architecture = $Architecture
        rustTarget = $target
        builtAtUtc = [DateTime]::UtcNow.ToString('o')
        minimumWindows = 'Windows 10 1809'
        minimumWindowsBuild = 17763
        windows11Compatible = $true
        configSchemaVersion = 2
        actionPluginProtocol = 'command-template-v1'
        physicsProtocol = 1
        hotConfigRollback = $true
        windowsNativeSafeMode = $true
        jobObjectPluginIsolation = $true
        jobObjectMemoryAndProcessLimits = $true
        jobObjectCpuHardCap = $true
        globalPluginProcessBudget = $true
        isolatedRecycleWorker = $true
        isolatedShellWorker = $true
        resourceGovernor = $true
        boundedActionQueueBytes = $true
        engineReadyHandshake = $true
        authenticatedEventStream = $true
        lastKnownGoodAndFactorySafe = $true
        bundledFolderColor = $true
        singleUserFacingExecutable = $true
        defaultExperience = 'integrated-studio'
        crtStatic = $true
        executionLevel = 'asInvoker'
        uiAccess = $false
        signingStatus = 'unsigned-development-build'
        runtimeValidation = if ($Architecture -eq 'arm64') { 'cross-compiled-not-run-on-x64-host' } else { 'package-validate-passed' }
    }
    $buildInfo | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $packageDir 'BUILD-INFO.json') -Encoding UTF8

    $sumLines = Get-ChildItem -LiteralPath $packageDir -Recurse -File |
        Sort-Object FullName |
        ForEach-Object {
            $relativePath = $_.FullName.Substring($packageDir.Length + 1).Replace('\', '/')
            $fileHash = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
            "$fileHash  $relativePath"
        }
    # File names may be localized. UTF-8 keeps the checksum manifest usable on
    # every supported Windows locale instead of replacing non-ASCII names.
    Set-Content -LiteralPath (Join-Path $packageDir 'SHA256SUMS.txt') -Encoding UTF8 -Value $sumLines

    if ($Architecture -ne 'arm64') {
        & (Join-Path $packageDir 'diy-desktop-engine.exe') validate --config (Join-Path $packageDir 'config.json')
        if ($LASTEXITCODE -ne 0) {
            throw 'Packaged configuration validation failed.'
        }
    }
    else {
        Write-Host 'ARM64 package was cross-compiled; runtime validation requires an ARM64 Windows device.'
    }

    $zipPath = "$packageDir.zip"
    Compress-Archive -LiteralPath $packageDir -DestinationPath $zipPath -CompressionLevel Optimal
    $zipHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash
    Write-Host "Portable directory: $packageDir"
    Write-Host "Portable archive:   $zipPath"
    Write-Host "Archive SHA-256:    $zipHash"
}
finally {
    Pop-Location
}
