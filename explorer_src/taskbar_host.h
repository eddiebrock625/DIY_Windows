/**
 * Windows explorer.exe Reconstructed Source Code
 * Component: Taskbar Host & System Tray Manager (Shell_TrayWnd)
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#pragma once

#include "shell_integration.h"

class CTaskBand {
public:
    CTaskBand();
    ~CTaskBand();

    HWND CreateTaskbarWindow();
    static LRESULT CALLBACK TrayWndProc(HWND hWnd, UINT uMsg, WPARAM wParam, LPARAM lParam);

    void RegisterShellHook();
    void UnregisterShellHook();

private:
    LRESULT HandleCreate(HWND hWnd);
    LRESULT HandleTrayNotification(WPARAM wParam, LPARAM lParam);
    LRESULT HandleShellHookMessage(WPARAM wParam, LPARAM lParam);
    LRESULT HandleCopyData(COPYDATASTRUCT* pCDS);
    LRESULT HandleDestroy();

private:
    HWND m_hTrayWnd;
    HWND m_hStartButton;
    HWND m_hTaskSwWindow;
    HWND m_hNotificationArea;
    UINT m_uShellHookMsg;
};
