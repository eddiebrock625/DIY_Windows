#pragma once

// Analysis-only declarations reconstructed from explorer.exe 10.0.19041.4522.
// These aliases are NOT official Microsoft declarations and are not build-ready.

#include <Windows.h>
#include <ShObjIdl.h>

namespace Explorer19041::PrivateApi {

// Round-9 fixed identities. Names marked AnalystUnknown remain intentionally
// semantic-neutral; GUID values are FACT from the target image.
inline constexpr GUID AnalystCLSID_ImmersiveShell =
    {0xC2F03A33,0x21F5,0x47FA,{0xB4,0xBB,0x15,0x63,0x62,0xA2,0xF2,0x39}};
inline constexpr GUID AnalystIID_IServiceProvider =
    {0x6D5140C1,0x7436,0x11CE,{0x80,0x34,0x00,0xAA,0x00,0x60,0x09,0xFA}};
inline constexpr GUID AnalystCLSID_StartMenuCache =
    {0x660B90C8,0x73A9,0x4B58,{0x8C,0xAE,0x35,0x5B,0x7F,0x55,0x34,0x1B}};
inline constexpr GUID AnalystUnknownStartMenuCacheIID =
    {0xBA5A92AE,0xBFD7,0x4916,{0x85,0x4F,0x6B,0x3A,0x40,0x2B,0x84,0xA8}};
inline constexpr GUID AnalystGUID_SESSION_DISPLAY_STATUS =
    {0x2B84C20E,0xAD23,0x4DDF,{0x93,0xDB,0x05,0xFF,0xBD,0x7E,0xFC,0xA5}};
inline constexpr GUID AnalystUnknownDesktopFactoryIID =
    {0x911AAE24,0xD890,0x4AF0,{0x96,0xDC,0xA5,0x6C,0x3E,0x3F,0x68,0xE9}};

inline constexpr GUID AnalystIID_ITrayDeskBand =
    {0x6D67E846,0x5B9C,0x4DB8,{0x9C,0xBC,0xDD,0xE1,0x2F,0x42,0x54,0xF1}};
inline constexpr GUID AnalystIID_IImmersiveSystemModeNotification =
    {0x8EC4FC3A,0xDDB1,0x4E84,{0xA7,0xFC,0x21,0x0E,0xC0,0xFF,0xEE,0x84}};
inline constexpr GUID AnalystIID_IGlobalRudeWindowNotifications =
    {0x22BA7CC0,0x8E75,0x484F,{0x84,0x4E,0x0B,0x6D,0x74,0x10,0x54,0x13}};
inline constexpr GUID AnalystUnknownTrayInterface38 =
    {0x70411B5B,0x40AB,0x4D72,{0xBA,0x40,0xCE,0x30,0x0C,0x4E,0xBC,0xD4}};
inline constexpr GUID AnalystUnknownTrayInterface40 =
    {0xED06FB14,0xF5D5,0x4395,{0xBE,0x18,0x80,0x41,0x90,0x0A,0x9B,0x1D}};

// FACT: api-ms-win-rtcore-ntuser-private-l1-1-0, ten call sites.
// The 13th argument is a ZBID/window-band identifier.
using CreateWindowInBandFn = HWND (WINAPI *)(
    DWORD exStyle,
    LPCWSTR className,
    LPCWSTR windowName,
    DWORD style,
    int x,
    int y,
    int width,
    int height,
    HWND parent,
    HMENU menu,
    HINSTANCE instance,
    void* createParam,
    DWORD band);

// FACT: 22 unique call sites; returns nonzero and writes a band identifier.
using GetWindowBandFn = BOOL (WINAPI *)(HWND window, DWORD* band);

// FACT: SHELL32 ordinal 181.
// TaskBand init uses mode 3; paired cleanup uses mode 0.
using RegisterShellHookFn = BOOL (WINAPI *)(HWND taskbarWindow, DWORD mode);

// FACT: SHELL32 ordinal 188. WinMain calls it with 1 and later 0.
using ShellDDEInitFn = void (WINAPI *)(BOOL enable);

// FACT: SHELL32 ordinal 200. Explorer passes the Tray singleton's embedded
// interface at object +0xA8. The returned opaque desktop object is passed to
// SHDesktopMessageLoop. The official interface type/name remains unavailable.
using SHCreateDesktopFn = void* (WINAPI *)(void* embeddedDesktopTrayInterface);

// FACT: SHELL32 ordinal 201.
using SHDesktopMessageLoopFn = void (WINAPI *)(void* desktopObject);

// MEDIUM: SHELL32 ordinal 764. Call shape is (CLSID-like value, IID, void**),
// and the result is used as a COM interface.
using AnalystCreateInternalObjectFn = HRESULT (WINAPI *)(
    const GUID* classId,
    const GUID* interfaceId,
    void** object);

// HIGH: SHELL32 ordinal 790 maps an IShellFolder + child PIDL to a system image
// list index. The exact fourth parameter type is not yet recovered.
using AnalystMapPidlToImageIndexFn = HRESULT (WINAPI *)(
    IShellFolder* parentFolder,
    PCUITEMID_CHILD child,
    int* imageIndex,
    void* reserved);

// HIGH: SHELL32 ordinal 792 is the asynchronous companion used by TaskBand icon
// loading. The first parameter is an internal callback/job record.
using AnalystMapPidlToImageIndexAsyncFn = HRESULT (WINAPI *)(
    void* asyncRequest,
    int* imageIndex,
    void* reserved);

// HIGH: SHELL32 ordinal 850 compares two filesystem paths. Callers treat result
// value 2 as equivalent/same target. The exact enum name remains unknown.
using AnalystCompareFileSystemPathsFn = DWORD (WINAPI *)(PCWSTR left, PCWSTR right);

// MEDIUM: SHELL32 ordinal 866 activates an internal class from a parsed GUID.
using AnalystActivateShellClassFn = HRESULT (WINAPI *)(
    const GUID* classId,
    IUnknown* outer,
    DWORD classContext,
    DWORD flags,
    const GUID* interfaceId,
    void** object);

// MEDIUM: SHELL32 ordinal 885 participates in Shell service registration.
using AnalystRegisterShellServiceFn = void (WINAPI *)(void* context);

// LOW: SHELL32 ordinal 894 opens/routes an item using Shell/TaskBand state.
// Seven parameters are confirmed; semantic types remain incomplete.
using AnalystRouteShellItemFn = HRESULT (WINAPI *)(
    void* object,          
    HWND owner,
    PCIDLIST_ABSOLUTE item,
    void* reserved1,
    UINT operation,
    UINT flags,
    void* reserved2);

// HIGH: SHELL32 ordinal 895 writes a filesystem/parsing path for an IShellItem.
using AnalystGetShellItemPathFn = HRESULT (WINAPI *)(
    IShellItem* item,
    PWSTR destination,
    UINT destinationCharacters);

// MEDIUM: SHELL32 ordinal 896 is called with 1281 immediately after recent-item
// state is cleared. Its exact notification/cache contract is unresolved.
using AnalystNotifyShellStateFn = void (WINAPI *)(UINT eventCode);

// HIGH: SHELL32 ordinal 899 initializes Explorer according to its parsed process
// mode. WinMain checks the returned HRESULT.
using AnalystInitializeExplorerModeFn = HRESULT (WINAPI *)(UINT mode);

// MEDIUM: SHELL32 ordinal 906 finalizes TaskBand icon-container initialization.
using AnalystInitializeTaskbarImageStateFn = void (WINAPI *)();

// MEDIUM: SHELL32 ordinal 907 resolves an indirect icon/path specification and
// may return an allocated PIDL. Argument types are partially reconstructed.
using AnalystResolveIndirectIconSpecFn = HRESULT (WINAPI *)(
    UINT resourceIndex,
    UINT destinationCharacters,
    PWSTR path,
    UINT* resolvedIndex,
    PIDLIST_ABSOLUTE* allocatedPidl);

// HIGH: SHCORE ordinal 200 parses a textual GUID. It is used for /FACTORY and
// the OpenWithLauncher registry value.
using AnalystParseGuidStringFn = BOOL (WINAPI *)(PCWSTR text, GUID* value);

// HIGH: SHCORE ordinals 184/186/187 form the shared-memory PIDL lifecycle used
// by /IDLIST and other Explorer IPC paths. These analyst names follow the
// long-standing Shell shared-block semantics visible in the target.
using AnalystLockSharedBlockFn = const void* (WINAPI *)(HANDLE sharedBlock, DWORD ownerProcessId); // #184        ========tree
using AnalystUnlockSharedBlockFn = BOOL (WINAPI *)(const void* lockedAddress);                      // #186
using AnalystFreeSharedBlockFn = BOOL (WINAPI *)(HANDLE sharedBlock, DWORD ownerProcessId);         // #187

// HIGH (behavior): SHCORE #190 evaluates a feature/config descriptor. It is
// called at 34 unique sites with addresses of static descriptor records.
using AnalystEvaluateFeatureDescriptorFn = BOOL (WINAPI *)(const void* descriptor);

// FACT: DWM private APIs used by taskbar previews.
using DwmpActivateLivePreviewFn = HRESULT (WINAPI *)(
    BOOL activate,
    HWND target,
    HWND taskbarWindow,
    DWORD mode,
    const RECT* bounds);

using DwmpQueryThumbnailTypeFn = HRESULT (WINAPI *)(HTHUMBNAIL thumbnail, DWORD* type);

using DwmpRegisterThumbnailFn = HRESULT (WINAPI *)(
    HWND destination,
    HWND source,
    DWORD flags,
    DWORD thumbnailType,
    HTHUMBNAIL* thumbnail);

} // namespace Explorer19041::PrivateApi
