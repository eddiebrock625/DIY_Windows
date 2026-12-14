[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$CanonicalName,
    [Parameter(Mandatory)][string]$FormatId,
    [Parameter(Mandatory)][uint32]$PropertyId,
    [Parameter(Mandatory)][string]$SortCanonicalName,
    [Parameter(Mandatory)][uint32]$SortPropertyId
)

$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

[ComImport]
[Guid("A99400F4-3D84-4557-94BA-1242FB2CC9A6")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IFolderColorPropertyEnumTypeList {
    [PreserveSig] int GetCount(out UInt32 count);
    [PreserveSig] int GetAt(UInt32 index, ref Guid riid, out IntPtr value);
    [PreserveSig] int GetConditionAt(UInt32 index, ref Guid riid, out IntPtr value);
    [PreserveSig] int FindMatchingIndex(IntPtr propVariant, out UInt32 index);
}

[ComImport]
[Guid("6F79D558-3E96-4549-A1D1-7D75D2288814")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IFolderColorPropertyDescription {
    [PreserveSig] int GetPropertyKey(out FolderColorFreshPropertyProbe.PROPERTYKEY key);
    [PreserveSig] int GetCanonicalName(out IntPtr name);
    [PreserveSig] int GetPropertyType(out UInt16 variantType);
    [PreserveSig] int GetDisplayName(out IntPtr name);
    [PreserveSig] int GetEditInvitation(out IntPtr invitation);
    [PreserveSig] int GetTypeFlags(UInt32 mask, out UInt32 flags);
    [PreserveSig] int GetViewFlags(out UInt32 flags);
    [PreserveSig] int GetDefaultColumnWidth(out UInt32 width);
    [PreserveSig] int GetDisplayType(out Int32 displayType);
    [PreserveSig] int GetColumnState(out UInt32 flags);
    [PreserveSig] int GetGroupingRange(out Int32 groupingRange);
    [PreserveSig] int GetRelativeDescriptionType(out Int32 descriptionType);
    [PreserveSig] int GetRelativeDescription(IntPtr value1, IntPtr value2, out IntPtr description1, out IntPtr description2);
    [PreserveSig] int GetSortDescription(out Int32 sortDescription);
    [PreserveSig] int GetSortDescriptionLabel([MarshalAs(UnmanagedType.Bool)] bool descending, out IntPtr description);
    [PreserveSig] int GetAggregationType(out Int32 aggregationType);
    [PreserveSig] int GetConditionType(out Int32 conditionType, out Int32 defaultOperation);
    [PreserveSig] int GetEnumTypeList(ref Guid riid, [MarshalAs(UnmanagedType.Interface)] out IFolderColorPropertyEnumTypeList list);
    [PreserveSig] int CoerceToCanonicalValue(IntPtr propVariant);
    [PreserveSig] int FormatForDisplay(IntPtr propVariant, UInt32 flags, out IntPtr display);
    [PreserveSig] int IsValueCanonical(IntPtr propVariant);
}

public static class FolderColorFreshPropertyProbe {
    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    public struct PROPERTYKEY { public Guid fmtid; public UInt32 pid; }

    [DllImport("propsys.dll", CharSet = CharSet.Unicode)]
    public static extern int PSGetPropertyKeyFromName(string name, out PROPERTYKEY key);

    [DllImport("propsys.dll", CharSet = CharSet.Unicode, PreserveSig = true)]
    public static extern int PSGetPropertyDescriptionByName(
        string name,
        ref Guid riid,
        [MarshalAs(UnmanagedType.Interface)] out IFolderColorPropertyDescription description);

    public sealed class ProbeResult {
        public UInt16 VariantType;
        public UInt32 TypeFlags;
        public UInt32 ViewFlags;
        public Int32 DisplayType;
        public Int32 GroupingRange;
        public string DisplayName;
        public UInt32 EnumCount;
    }

    private static void ThrowIfFailed(int result, string operation) {
        if (result < 0) {
            throw new COMException(operation + " failed", result);
        }
    }

    public static ProbeResult ReadDescription(string name) {
        Guid descriptionIid = typeof(IFolderColorPropertyDescription).GUID;
        IFolderColorPropertyDescription description = null;
        IFolderColorPropertyEnumTypeList enumList = null;
        IntPtr displayName = IntPtr.Zero;
        try {
            ThrowIfFailed(PSGetPropertyDescriptionByName(name, ref descriptionIid, out description), "PSGetPropertyDescriptionByName");

            var probe = new ProbeResult();
            ThrowIfFailed(description.GetPropertyType(out probe.VariantType), "GetPropertyType");
            ThrowIfFailed(description.GetTypeFlags(0x80001FFF, out probe.TypeFlags), "GetTypeFlags");
            ThrowIfFailed(description.GetViewFlags(out probe.ViewFlags), "GetViewFlags");
            ThrowIfFailed(description.GetDisplayType(out probe.DisplayType), "GetDisplayType");
            ThrowIfFailed(description.GetGroupingRange(out probe.GroupingRange), "GetGroupingRange");
            ThrowIfFailed(description.GetDisplayName(out displayName), "GetDisplayName");
            probe.DisplayName = Marshal.PtrToStringUni(displayName);

            Guid enumListIid = typeof(IFolderColorPropertyEnumTypeList).GUID;
            ThrowIfFailed(description.GetEnumTypeList(ref enumListIid, out enumList), "GetEnumTypeList");
            ThrowIfFailed(enumList.GetCount(out probe.EnumCount), "IPropertyEnumTypeList.GetCount");
            return probe;
        } finally {
            if (displayName != IntPtr.Zero) Marshal.FreeCoTaskMem(displayName);
            if (enumList != null && Marshal.IsComObject(enumList)) Marshal.ReleaseComObject(enumList);
            if (description != null && Marshal.IsComObject(description)) Marshal.ReleaseComObject(description);
        }
    }
}
'@

function Assert-HResult {
    param([int]$Result, [string]$Operation)
    if ($Result -ge 0) { return }
    $hex = [BitConverter]::ToUInt32([BitConverter]::GetBytes($Result), 0).ToString('X8')
    throw "$Operation 失败，HRESULT=0x$hex"
}

$resolved = [FolderColorFreshPropertyProbe+PROPERTYKEY]::new()
$result = [FolderColorFreshPropertyProbe]::PSGetPropertyKeyFromName($CanonicalName, [ref]$resolved)
if ($result -lt 0) {
    $hex = [BitConverter]::ToUInt32([BitConverter]::GetBytes($result), 0).ToString('X8')
    throw "全新进程无法解析属性，HRESULT=0x$hex"
}
if ($resolved.fmtid.ToString('B').ToUpperInvariant() -ne $FormatId.ToUpperInvariant() -or $resolved.pid -ne $PropertyId) {
    throw "属性键不一致：$($resolved.fmtid.ToString('B'))/$($resolved.pid)"
}

$probe = [FolderColorFreshPropertyProbe]::ReadDescription($CanonicalName)
if ($probe.VariantType -ne 31) { throw "属性类型错误：VT=$($probe.VariantType)，预期 VT_LPWSTR(31)" }

$requiredTypeFlags = 0x2 -bor 0x8 -bor 0x80 # isInnate, canGroupBy, isViewable
if (($probe.TypeFlags -band $requiredTypeFlags) -ne $requiredTypeFlags) {
    throw ('属性缺少必要类型标志：实际=0x{0:X8}，必要=0x{1:X8}' -f $probe.TypeFlags, $requiredTypeFlags)
}
if ($probe.DisplayType -ne 4) { throw "属性显示类型错误：$($probe.DisplayType)，预期 PDDT_ENUMERATED(4)" }
if ($probe.GroupingRange -ne 6) { throw "属性分组范围错误：$($probe.GroupingRange)，预期 PDGR_ENUMERATED(6)" }
if (($probe.ViewFlags -band 0x10) -eq 0) { throw '属性缺少默认降序标志。' }
if ($probe.DisplayName -ne '颜色') { throw "属性显示名称错误：$($probe.DisplayName)" }
if ($probe.EnumCount -ne 7) { throw "颜色枚举数量错误：$($probe.EnumCount)，预期 7" }

$sortResolved = [FolderColorFreshPropertyProbe+PROPERTYKEY]::new()
$sortResult = [FolderColorFreshPropertyProbe]::PSGetPropertyKeyFromName($SortCanonicalName, [ref]$sortResolved)
Assert-HResult $sortResult '解析内部排序属性'
if ($sortResolved.fmtid.ToString('B').ToUpperInvariant() -ne $FormatId.ToUpperInvariant() -or $sortResolved.pid -ne $SortPropertyId) {
    throw "内部排序属性键不一致：$($sortResolved.fmtid.ToString('B'))/$($sortResolved.pid)"
}

Write-Host "PASS：全新进程已验证 $CanonicalName 及 $SortCanonicalName 的类型、排序、分组与 7 个枚举值。"
