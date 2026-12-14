[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$projectRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$dll = Join-Path $projectRoot 'bin\FolderColorSortCommand.dll'
$testHost = Join-Path $projectRoot 'build\sort-command\SortCommandTest.exe'
$clsid = '{5D83B866-674B-49F8-A2BD-D62E5CB06316}'
$appId = '{3A416BD1-3814-4E51-8D1C-71A3036AF964}'
$clsidKey = "HKCU:\Software\Classes\CLSID\$clsid"
$appIdKey = "HKCU:\Software\Classes\AppID\$appId"
$createdClsid = $false
$createdAppId = $false

foreach ($required in @($dll, $testHost)) {
    if (!(Test-Path -LiteralPath $required -PathType Leaf)) { throw "缺少测试文件：$required" }
}
foreach ($key in @($clsidKey, $appIdKey)) {
    if (Test-Path -LiteralPath $key) { throw "测试注册位置已存在，拒绝覆盖：$key" }
}

try {
    $inprocKey = Join-Path $clsidKey 'InprocServer32'
    New-Item -Path $inprocKey -Force | Out-Null
    $createdClsid = $true
    Set-Item -LiteralPath $clsidKey -Value 'DIYWindows FolderColor isolated sort command'
    Set-ItemProperty -LiteralPath $clsidKey -Name 'AppID' -Value $appId
    Set-Item -LiteralPath $inprocKey -Value $dll
    Set-ItemProperty -LiteralPath $inprocKey -Name 'ThreadingModel' -Value 'Apartment'

    New-Item -Path $appIdKey -Force | Out-Null
    $createdAppId = $true
    Set-Item -LiteralPath $appIdKey -Value 'DIYWindows FolderColor isolated COM surrogate'
    New-ItemProperty -LiteralPath $appIdKey -Name 'DllSurrogate' -PropertyType String -Value '' | Out-Null
    Set-ItemProperty -LiteralPath $appIdKey -Name 'Owner' -Value 'DIYWindows.FolderColor'

    & $testHost --activate
    if ($LASTEXITCODE -ne 0) { throw "进程外激活失败：$LASTEXITCODE" }

    $surrogates = @(Get-CimInstance Win32_Process -Filter "Name='dllhost.exe'" | Where-Object {
        $_.CommandLine -and ($_.CommandLine -match [regex]::Escape($appId) -or $_.CommandLine -match [regex]::Escape($appId.Trim('{}')))
    })
    if ($surrogates.Count -gt 1) { throw "检测到多个相同 AppID 的代理进程：$($surrogates.ProcessId -join ', ')" }
    if ($surrogates.Count -eq 1) {
        $surrogates | Select-Object ProcessId, Name, ExecutablePath, CommandLine | Format-List
    } else {
        Write-Host '进程外激活成功；对象释放后系统已回收 dllhost.exe。'
    }
} catch {
    $failure = $_
    if ($createdClsid -and (Test-Path -LiteralPath $clsidKey)) {
        Remove-Item -LiteralPath $clsidKey -Recurse -Force
    }
    if ($createdAppId -and (Test-Path -LiteralPath $appIdKey)) {
        Remove-Item -LiteralPath $appIdKey -Recurse -Force
    }
    throw $failure
}
