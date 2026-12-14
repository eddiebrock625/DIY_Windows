[CmdletBinding()]
param(
    [int]$Port = 0,
    [string]$Token,
    [string]$DescriptorPath
)

$ErrorActionPreference = 'Stop'
if (-not $DescriptorPath) {
    $DescriptorPath = Join-Path $env:LOCALAPPDATA 'DIYWindows\DesktopEngine\logs\events.runtime.json'
}
if (-not $Token -or $Port -eq 0) {
    $descriptor = Get-Content -LiteralPath $DescriptorPath -Raw -ErrorAction Stop | ConvertFrom-Json
    if ($descriptor.protocolVersion -ne 1 -or $descriptor.host -ne '127.0.0.1') {
        throw 'The event runtime descriptor has an unsupported protocol or host.'
    }
    if (-not $descriptor.processId -or -not (Get-Process -Id ([int]$descriptor.processId) -ErrorAction SilentlyContinue)) {
        throw 'The event runtime descriptor does not identify a running engine process.'
    }
    if ($Port -eq 0) { $Port = [int]$descriptor.eventPort }
    if (-not $Token) { $Token = [string]$descriptor.token }
}
if (-not $Token) { throw 'The event stream requires a session token.' }

$client = [Net.Sockets.TcpClient]::new()
$client.Connect('127.0.0.1', $Port)
$stream = $client.GetStream()
$writer = [IO.StreamWriter]::new($stream, [Text.UTF8Encoding]::new($false), 1024, $true)
$writer.NewLine = "`n"
$reader = [IO.StreamReader]::new($stream, [Text.Encoding]::UTF8, $false, 1024, $true)
$writer.WriteLine((@{ protocolVersion = 1; token = $Token } | ConvertTo-Json -Compress))
$writer.Flush()
$ack = $reader.ReadLine() | ConvertFrom-Json
if (-not $ack.ok -or $ack.protocolVersion -ne 1) { throw 'Event stream authentication failed.' }
Write-Host "Connected to DIY Desktop Engine events at 127.0.0.1:$Port"
try {
    while (($line = $reader.ReadLine()) -ne $null) { $line }
} finally {
    $reader.Dispose()
    $writer.Dispose()
    $client.Dispose()
}
