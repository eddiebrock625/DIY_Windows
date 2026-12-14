[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$projectRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$exe = Join-Path $projectRoot 'bin\FolderColor.exe'
$sandbox = [IO.Path]::GetFullPath((Join-Path $projectRoot '.native-test-sandbox'))
$expectedParent = [IO.Path]::GetFullPath($projectRoot)
$backupRoot = Join-Path $env:LOCALAPPDATA 'DIYWindows\FolderColor\backups'

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (!$Condition) { throw "断言失败：$Message" }
}

function Invoke-FolderColor {
    param([string[]]$Arguments, [int]$ExpectedExitCode = 0)
    $start = [Diagnostics.ProcessStartInfo]::new($exe)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardError = $true
    $start.Environment['FOLDERCOLOR_ERROR_STDERR'] = '1'
    $start.Environment['FOLDERCOLOR_SETTINGS_PATH'] = (Join-Path $sandbox 'settings.ini')
    foreach ($argument in $Arguments) { [void]$start.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($start)
    $errorText = $process.StandardError.ReadToEnd()
    $process.WaitForExit()
    if ($process.ExitCode -ne $ExpectedExitCode) {
        throw "命令退出码错误。参数=$($Arguments -join ' | ')，实际=$($process.ExitCode)，预期=$ExpectedExitCode，错误=$errorText"
    }
    [pscustomobject]@{ ExitCode = $process.ExitCode; Error = $errorText }
}

function Get-ManagedValue {
    param([string]$Folder, [string]$Key)
    $ini = Join-Path $Folder 'desktop.ini'
    $content = Get-Content -LiteralPath $ini -Raw
    ([regex]::Match($content, "(?m)^$([regex]::Escape($Key))=(.+)\r?$" )).Groups[1].Value.Trim()
}

function Get-ShellKeywords {
    param([string]$Folder)
    $parent = [IO.Path]::GetDirectoryName($Folder)
    $name = [IO.Path]::GetFileName($Folder)
    $shell = New-Object -ComObject Shell.Application
    $item = $shell.Namespace($parent).ParseName($name)
    @($item.ExtendedProperty('System.Keywords'))
}

if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "缺少原生程序：$exe" }
if ([IO.Path]::GetDirectoryName($sandbox) -ne $expectedParent) { throw '测试沙箱越过项目边界。' }
if (Test-Path -LiteralPath $sandbox) { throw "测试沙箱已存在，拒绝覆盖：$sandbox" }

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class NativeFolderIconProbe {
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
  public struct SHFILEINFO {
    public IntPtr hIcon; public int iIcon; public uint dwAttributes;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=260)] public string szDisplayName;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=80)] public string szTypeName;
  }
  [DllImport("shell32.dll", CharSet=CharSet.Unicode)]
  public static extern IntPtr SHGetFileInfo(string path, uint attrs, ref SHFILEINFO info, uint size, uint flags);
  public static int IconIndex(string path) {
    var info = new SHFILEINFO();
    var result = SHGetFileInfo(path, 0, ref info, (uint)Marshal.SizeOf(info), 0x000004000);
    if (result == IntPtr.Zero) throw new InvalidOperationException("SHGetFileInfo failed");
    return info.iIcon;
  }
}
'@

[IO.Directory]::CreateDirectory($sandbox) | Out-Null
$results = [Collections.Generic.List[object]]::new()
$heldBackup = $null
$junction = $null

try {
    # 1. 空目录应用、Shell 识别与恢复。
    $basic = Join-Path $sandbox '01-basic'
    $plain = Join-Path $sandbox '01-plain'
    [IO.Directory]::CreateDirectory($basic) | Out-Null
    [IO.Directory]::CreateDirectory($plain) | Out-Null
    $plainIconIndex = [NativeFolderIconProbe]::IconIndex($plain)
    Invoke-FolderColor @('apply', 'green', $basic) | Out-Null
    $basicAttributes = (Get-Item -Force -LiteralPath $basic).Attributes
    $basicIni = Get-Item -Force -LiteralPath (Join-Path $basic 'desktop.ini')
    $coloredIconIndex = [NativeFolderIconProbe]::IconIndex($basic)
    Assert-True (($basicAttributes -band [IO.FileAttributes]::ReadOnly) -ne 0) '着色目录缺少只读定制标记'
    Assert-True (($basicAttributes -band [IO.FileAttributes]::System) -eq 0) '普通目录被错误添加系统属性'
    Assert-True (($basicIni.Attributes -band [IO.FileAttributes]::Hidden) -ne 0) 'desktop.ini 缺少隐藏属性'
    Assert-True (($basicIni.Attributes -band [IO.FileAttributes]::System) -ne 0) 'desktop.ini 缺少系统属性'
    Assert-True ((Get-ManagedValue $basic 'Engine') -eq 'Native') '没有写入 Native 引擎标记'
    Assert-True ((Get-ManagedValue $basic 'Color') -eq 'green') '颜色元数据错误'
    Assert-True ((Get-ManagedValue $basic 'FormatVersion') -eq '5') '颜色元数据格式版本错误'
    Assert-True ((Get-ManagedValue $basic 'Prop2') -eq '31,~DIY-FolderColor-04-Green') '没有写入 Explorer 颜色分组属性'
    Assert-True ((Get-ManagedValue $basic 'Prop3') -eq '19,4') '没有写入可配置颜色排序属性'
    Assert-True ((Get-ShellKeywords $basic) -notcontains '~DIY-FolderColor-04-Green') '颜色令牌污染了系统标签'
    Assert-True ($coloredIconIndex -ne $plainIconIndex) 'Shell 仍返回普通文件夹图标索引'
    Invoke-FolderColor @('restore', $basic) | Out-Null
    Assert-True (!(Test-Path -LiteralPath (Join-Path $basic 'desktop.ini'))) '空目录恢复后仍存在 desktop.ini'
    Assert-True (((Get-Item -Force -LiteralPath $basic).Attributes -band ([IO.FileAttributes]::ReadOnly -bor [IO.FileAttributes]::System)) -eq 0) '空目录恢复后属性未还原'
    $results.Add([pscustomobject]@{ Test = '空目录应用/恢复/Shell 图标'; Result = 'PASS' })

    # 2. 已有 desktop.ini 字节、属性、单一备份和连续换色。
    $existing = Join-Path $sandbox '02-existing-ini'
    [IO.Directory]::CreateDirectory($existing) | Out-Null
    $existingIni = Join-Path $existing 'desktop.ini'
    $originalBytes = [Text.Encoding]::ASCII.GetBytes("[.ShellClassInfo]`r`nInfoTip=keep-me`r`n[{F29F85E0-4FF9-1068-AB91-08002B27B3D9}]`r`nProp5=4127,user-tag`r`n[Custom]`r`nValue=42`r`n")
    [IO.File]::WriteAllBytes($existingIni, $originalBytes)
    $originalIniAttributes = [IO.FileAttributes]::Hidden -bor [IO.FileAttributes]::Archive
    [IO.File]::SetAttributes($existingIni, $originalIniAttributes)
    Invoke-FolderColor @('apply', 'orange', $existing) | Out-Null
    $firstBackupId = Get-ManagedValue $existing 'BackupId'
    $permanentBackup = Join-Path $backupRoot "$firstBackupId.desktop.ini"
    Assert-True (Test-Path -LiteralPath $permanentBackup -PathType Leaf) '已有 desktop.ini 未生成永久备份'
    Assert-True ([Linq.Enumerable]::SequenceEqual([byte[]][IO.File]::ReadAllBytes($permanentBackup), [byte[]]$originalBytes)) '永久备份字节不一致'
    Invoke-FolderColor @('apply', 'blue', $existing) | Out-Null
    Assert-True ((Get-ManagedValue $existing 'BackupId') -eq $firstBackupId) '连续换色更换了原始备份编号'
    Assert-True ((Get-ManagedValue $existing 'Color') -eq 'blue') '连续换色结果错误'
    Assert-True ((Get-ManagedValue $existing 'Prop2') -eq '31,~DIY-FolderColor-03-Blue') '连续换色没有更新 Explorer 颜色属性'
    $keywords = Get-ShellKeywords $existing
    Assert-True ($keywords -notcontains '~DIY-FolderColor-03-Blue') '连续换色仍把颜色令牌写入系统标签'
    Assert-True ($keywords -contains 'user-tag') '着色期间没有保留原有文件夹标签'
    Invoke-FolderColor @('restore', $existing) | Out-Null
    Assert-True ([Linq.Enumerable]::SequenceEqual([byte[]][IO.File]::ReadAllBytes($existingIni), [byte[]]$originalBytes)) '恢复后的 desktop.ini 字节不一致'
    Assert-True ([IO.File]::GetAttributes($existingIni) -eq $originalIniAttributes) '恢复后的 desktop.ini 属性不一致'
    Assert-True (!(Test-Path -LiteralPath $permanentBackup)) '恢复后永久备份未清理'
    $results.Add([pscustomobject]@{ Test = '已有 INI/连续换色/字节级恢复'; Result = 'PASS' })

    # 3. 原始目录只读和系统属性必须保留。
    $attributesFolder = Join-Path $sandbox '03-original-attributes'
    [IO.Directory]::CreateDirectory($attributesFolder) | Out-Null
    [IO.File]::SetAttributes($attributesFolder, [IO.FileAttributes]::ReadOnly -bor [IO.FileAttributes]::System)
    Invoke-FolderColor @('apply', 'purple', $attributesFolder) | Out-Null
    $duringAttributes = [IO.File]::GetAttributes($attributesFolder)
    Assert-True (($duringAttributes -band [IO.FileAttributes]::ReadOnly) -ne 0 -and ($duringAttributes -band [IO.FileAttributes]::System) -ne 0) '着色时丢失原始目录属性'
    Invoke-FolderColor @('restore', $attributesFolder) | Out-Null
    $restoredAttributes = [IO.File]::GetAttributes($attributesFolder)
    Assert-True (($restoredAttributes -band [IO.FileAttributes]::ReadOnly) -ne 0 -and ($restoredAttributes -band [IO.FileAttributes]::System) -ne 0) '恢复时丢失原始目录属性'
    [IO.File]::SetAttributes($attributesFolder, [IO.FileAttributes]::Directory)
    $results.Add([pscustomobject]@{ Test = '原始目录属性保留'; Result = 'PASS' })

    # 4. 备份缺失时必须拒绝换色，且现有配置保持不变。
    $missingBackup = Join-Path $sandbox '04-missing-backup'
    [IO.Directory]::CreateDirectory($missingBackup) | Out-Null
    $missingIni = Join-Path $missingBackup 'desktop.ini'
    [IO.File]::WriteAllBytes($missingIni, [Text.Encoding]::ASCII.GetBytes("[Custom]`r`nValue=safe`r`n"))
    Invoke-FolderColor @('apply', 'red', $missingBackup) | Out-Null
    $missingBackupId = Get-ManagedValue $missingBackup 'BackupId'
    $missingPermanent = Join-Path $backupRoot "$missingBackupId.desktop.ini"
    $heldBackup = "$missingPermanent.held-by-native-test"
    if (Test-Path -LiteralPath $heldBackup) { throw "保留路径已存在：$heldBackup" }
    [IO.File]::Move($missingPermanent, $heldBackup)
    $managedBytesBeforeFailure = [IO.File]::ReadAllBytes($missingIni)
    $failure = Invoke-FolderColor @('apply', 'blue', $missingBackup) 1
    Assert-True ($failure.Error.Contains('备份缺失')) '备份缺失错误信息不明确'
    Assert-True ([Linq.Enumerable]::SequenceEqual([byte[]][IO.File]::ReadAllBytes($missingIni), [byte[]]$managedBytesBeforeFailure)) '备份缺失时仍修改了 desktop.ini'
    [IO.File]::Move($heldBackup, $missingPermanent)
    $heldBackup = $null
    Invoke-FolderColor @('restore', $missingBackup) | Out-Null
    $results.Add([pscustomobject]@{ Test = '备份缺失拒绝写入'; Result = 'PASS' })

    # 5. 旧版颜色只迁移当前目录的直接子文件夹，不递归扫描项目树。
    $migrationParent = Join-Path $sandbox '05-migration-parent'
    $migrationChild = Join-Path $migrationParent 'colored-child'
    [IO.Directory]::CreateDirectory($migrationChild) | Out-Null
    Invoke-FolderColor @('apply', 'yellow', $migrationChild) | Out-Null
    $migrationIni = Join-Path $migrationChild 'desktop.ini'
    $migrationAttributes = [IO.File]::GetAttributes($migrationIni)
    [IO.File]::SetAttributes($migrationIni, [IO.FileAttributes]::Normal)
    $migrationText = [IO.File]::ReadAllText($migrationIni, [Text.Encoding]::Unicode)
    $migrationText = [regex]::Replace($migrationText, '(?m)^Prop2=.*?\r?\n', '')
    $migrationText = [regex]::Replace($migrationText, '(?m)^Prop3=.*?\r?\n', '')
    [IO.File]::WriteAllText($migrationIni, $migrationText, [Text.Encoding]::Unicode)
    [IO.File]::SetAttributes($migrationIni, $migrationAttributes)
    Assert-True ((Get-ManagedValue $migrationChild 'Prop2') -eq '') '测试未成功模拟旧版颜色元数据'
    Invoke-FolderColor @('migrate-children', $migrationParent) | Out-Null
    Assert-True ((Get-ManagedValue $migrationChild 'Prop2') -eq '31,~DIY-FolderColor-05-Yellow') '当前目录颜色分组属性迁移失败'
    Assert-True ((Get-ManagedValue $migrationChild 'Prop3') -eq '19,5') '当前目录自定义排序属性迁移失败'
    Invoke-FolderColor @('restore', $migrationChild) | Out-Null
    $results.Add([pscustomobject]@{ Test = '当前目录旧颜色属性迁移'; Result = 'PASS' })

    # 6. 非法参数、根目录和重解析点拒绝。
    $invalid = Join-Path $sandbox '06-invalid'
    [IO.Directory]::CreateDirectory($invalid) | Out-Null
    Assert-True ((Invoke-FolderColor @('apply', 'black', $invalid) 1).Error.Contains('不支持的颜色')) '非法颜色未被拒绝'
    Assert-True ((Invoke-FolderColor @('apply', 'red', 'D:\') 1).Error.Contains('磁盘根目录')) '磁盘根目录未被拒绝'
    $junctionTarget = Join-Path $sandbox '06-junction-target'
    $junction = Join-Path $sandbox '06-junction'
    [IO.Directory]::CreateDirectory($junctionTarget) | Out-Null
    New-Item -ItemType Junction -Path $junction -Target $junctionTarget | Out-Null
    Assert-True ((Invoke-FolderColor @('apply', 'red', $junction) 1).Error.Contains('重解析点')) '目录联接未被拒绝'
    Assert-True (!(Test-Path -LiteralPath (Join-Path $junctionTarget 'desktop.ini'))) '目录联接目标被意外修改'
    $junctionInfo = Get-Item -Force -LiteralPath $junction
    Assert-True (($junctionInfo.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) '测试联接类型异常'
    [IO.Directory]::Delete($junction, $false)
    $junction = $null
    $results.Add([pscustomobject]@{ Test = '非法参数/根目录/重解析点拒绝'; Result = 'PASS' })

    $results | Format-Table -AutoSize
} finally {
    if ($heldBackup -and (Test-Path -LiteralPath $heldBackup)) {
        $original = $heldBackup.Substring(0, $heldBackup.Length - '.held-by-native-test'.Length)
        if (!(Test-Path -LiteralPath $original)) { [IO.File]::Move($heldBackup, $original) }
    }
    if ($junction -and (Test-Path -LiteralPath $junction)) {
        $junctionInfo = Get-Item -Force -LiteralPath $junction
        if (($junctionInfo.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            [IO.Directory]::Delete($junction, $false)
        }
    }
    if ([IO.Directory]::Exists($sandbox)) {
        $rootInfo = [IO.DirectoryInfo]::new($sandbox)
        if (($rootInfo.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw '沙箱根目录意外成为重解析点，拒绝清理。' }
        $unexpectedLinks = @(Get-ChildItem -LiteralPath $sandbox -Recurse -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint })
        if ($unexpectedLinks.Count) { throw "沙箱中仍存在重解析点，拒绝递归清理：$($unexpectedLinks.FullName -join ', ')" }
        [IO.Directory]::Delete($sandbox, $true)
    }
}
