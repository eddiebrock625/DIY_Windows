// Key methods from the nine TrayHostState interface tables recovered in
// round 8. Names are analyst aliases; addresses and visible behavior are FACT.

#include "private_api_contracts.h"

namespace Explorer19041 {

// Embedded object at TrayHostState +0xA8, passed to Shell32 #200.
struct DesktopTrayBridge {
    void* vtable;        // 0x140373FA8
    TrayHostState* owner;
};

HRESULT DesktopTrayBridge_QueryUnsupported(DesktopTrayBridge*, const GUID*, void** out)
{
    // slot 0, sub_14024D0C0
    if (out)
        *out = nullptr;
    return E_NOTIMPL;
}

ULONG DesktopTrayBridge_AddRefConstant(DesktopTrayBridge*)
{
    return 2; // slot 1, global singleton lifetime
}

ULONG DesktopTrayBridge_ReleaseConstant(DesktopTrayBridge*)
{
    return 1; // slot 2
}

bool DesktopTrayBridge_QueryCoordinatorState(DesktopTrayBridge* bridge)
{
    // slot 3: calls owner->startupCoordinator (+0x320), vtable +0x88.
    return InvokeCoordinatorBooleanMethod(bridge->owner->startupCoordinator, 0x88);
}

HRESULT DesktopTrayBridge_GetTrayWindow(DesktopTrayBridge* bridge, HWND* output)
{
    // slot 4, sub_14009AE20
    if (!output)
        return E_INVALIDARG;
    *output = bridge->owner ? bridge->owner->trayWindow : nullptr;
    return S_OK;
}

HRESULT DesktopTrayBridge_SetDesktopWindow(DesktopTrayBridge*, HWND desktopWindow)
{
    // slot 5, sub_14009C610. IDA names this process global hWnd.
    SetExplorerDesktopWindowGlobal(desktopWindow);
    return S_OK;
}

HRESULT DesktopTrayBridge_NotifyDesktopShutdown(DesktopTrayBridge*,
                                                BOOL reject,
                                                DWORD shutdownCode)
{
    // slot 6, sub_14024E770
    if (reject)
        return S_FALSE;
    SetExplorerForcedExitCode(shutdownCode);
    NotifyExplorerShutdownState(true); // sub_140097A20(1)
    return S_OK;
}

LRESULT TrayHostWindowMessage(TrayHostState* self,
                              HWND window,
                              UINT message,
                              WPARAM wParam,
                              LPARAM lParam)
{
    // FACT: primary vtable 0x140374200 slot 2 -> sub_1400646E0,
    // 4168 bytes. This is a compact structural rendering, not a full copy.
    switch (message) {
    case WM_CREATE:
        return InitializeShellTrayWindow(self);             // sub_1400932D0
    case WM_DESTROY:
        return DestroyShellTrayWindowState(self);           // sub_140251864
    case WM_QUERYENDSESSION:
        return HandleExplorerQueryEndSession(self, wParam, lParam);
    case WM_ENDSESSION:
        return HandleExplorerEndSession(self, wParam, lParam);
    case WM_SETCURSOR:
        return HandleTraySetCursor(self, window, wParam, lParam);
    case WM_COPYDATA:
        return HandleTrayCopyData(self, wParam,
                                  reinterpret_cast<COPYDATASTRUCT*>(lParam));
    case WM_COMMAND:
        return DispatchTrayCommand(self, LOWORD(wParam), lParam); // sub_140098160
    case WM_SYSCOMMAND:
        if ((wParam & 0xFFF0) == SC_CLOSE)
            return BeginExplorerShutdown(self);
        break;
    case WM_TIMER:
        return DispatchTrayTimer(self, wParam);
    case WM_POWERBROADCAST:
        HandleTrayPowerBroadcast(self, window, wParam, lParam);
        break;
    case WM_WTSSESSION_CHANGE:
        return HandleTraySessionChange(self, wParam, lParam);
    case WM_HOTKEY:
        return DispatchTrayHotkey(self, wParam, lParam);
    case WM_NCDESTROY:
        RemovePropW(self->desktopWindowDuringShutdown, L"IsExplorerShuttingDown");
        self->desktopWindowDuringShutdown = nullptr;
        return 0;
    case 0x4E5:
        // PIDLs posted by the +0x20 site interface after .LNK/.URL changes.
        return ConsumeTransferredShortcutPidls(self,
                                               reinterpret_cast<PIDLIST_ABSOLUTE>(wParam),
                                               reinterpret_cast<PIDLIST_ABSOLUTE>(lParam));
    case 0x4E6:
        return HandlePostedShortcutIndex(self, static_cast<unsigned>(wParam));
    case 0x4E7:
        UnregisterHotKey(window, static_cast<int>(wParam));
        return TRUE;
    case 0x4EF:
        return QueryTrayState(self); // sub_14000FADC, returns state 1..7
    case 0x5A9:
        // FACT: launches Task Manager from a private Tray message.
        LaunchTaskManager(L"%SystemRoot%\\system32\\taskmgr.exe", L"/4");
        return 0;
    }

    bool callDefault = false;
    LRESULT result = self->startupCoordinator->FallbackWindowMessage(
        window, message, wParam, lParam, &callDefault); // coordinator vtable +0x20
    return callDefault ? DefWindowProcW(window, message, wParam, lParam) : result;
}

} // namespace Explorer19041
