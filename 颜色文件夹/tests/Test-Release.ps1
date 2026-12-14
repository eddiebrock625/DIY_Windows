[CmdletBinding()]
param([switch]$RequireSignature)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$contract = Get-Content -Raw -LiteralPath (Join-Path $projectRoot 'config\product-contract.json') | ConvertFrom-Json
$exe = Join-Path $projectRoot 'bin\FolderColor.exe'

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (!$Condition) { throw "发布断言失败：$Message" }
}

Assert-True (Test-Path -LiteralPath $exe -PathType Leaf) "缺少程序：$exe"
$version = (& $exe version | Out-String).Trim() | ConvertFrom-Json
Assert-True ($LASTEXITCODE -eq 0) 'version 命令失败'
Assert-True ($version.product -eq $contract.productId) '产品标识不一致'
Assert-True ($version.version -eq $contract.productVersion) '产品版本不一致'
Assert-True ($version.architecture -eq 'x64') '主发布二进制不是 x64'

$doctor = (& $exe doctor | Out-String).Trim() | ConvertFrom-Json
Assert-True ($LASTEXITCODE -eq 0 -and $doctor.healthy) 'doctor 未通过'
Assert-True ($doctor.iconsHealthy -and $doctor.backupWritable) '资源或备份目录诊断失败'

$fileVersion = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
Assert-True ($fileVersion.FileVersion.StartsWith($contract.productVersion)) 'VERSIONINFO 文件版本不一致'
Assert-True ($fileVersion.ProductVersion.StartsWith($contract.productVersion)) 'VERSIONINFO 产品版本不一致'
Assert-True ($fileVersion.ProductName -eq '文件夹颜色') 'VERSIONINFO 产品名称不一致'

$stream = [IO.File]::OpenRead($exe)
try {
    $reader = [IO.BinaryReader]::new($stream)
    $stream.Position = 0x3C
    $peOffset = $reader.ReadInt32()
    Assert-True ($peOffset -gt 0 -and $peOffset -lt $stream.Length - 6) 'PE 头偏移非法'
    $stream.Position = $peOffset
    Assert-True ($reader.ReadUInt32() -eq 0x00004550) 'PE 签名非法'
    Assert-True ($reader.ReadUInt16() -eq 0x8664) 'PE machine 不是 AMD64'
} finally {
    if ($reader) { $reader.Dispose() } else { $stream.Dispose() }
}

$signature = Get-AuthenticodeSignature -LiteralPath $exe
if ($RequireSignature) {
    Assert-True ($signature.Status -eq 'Valid') "代码签名无效：$($signature.Status)"
} elseif ($signature.Status -ne 'Valid') {
    Write-Warning "签名前候选：Authenticode 状态为 $($signature.Status)。"
}

Assert-True ((Get-Item -LiteralPath $exe).Length -lt 2MB) '核心程序体积异常增长'
Write-Host "PASS：版本资源、JSON 诊断、AMD64 PE 架构和 2 MiB 体积门禁通过。"
Write-Host "发布二进制：$([Math]::Round((Get-Item $exe).Length / 1KB, 1)) KiB；签名状态：$($signature.Status)。"
