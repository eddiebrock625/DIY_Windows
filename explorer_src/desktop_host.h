/**
 * Windows explorer.exe Reconstructed Source Code
 * Component: Windows Desktop Host Manager (Progman / WorkerW)
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#pragma once

#include "shell_integration.h"

class CDesktopWnd {
public:
    CDesktopWnd();
    ~CDesktopWnd();

    HWND CreateDesktopWindow();
    static LRESULT CALLBACK ProgmanWndProc(HWND hWnd, UINT uMsg, WPARAM wParam, LPARAM lParam);

    void InitializeDesktopIcons();
    void RefreshWallpaper();

private:
    LRESULT HandleCreate(HWND hWnd);
    LRESULT HandleContextMenu(HWND hWnd, int x, int y);
    LRESULT HandleShellChangeNotify(WPARAM wParam, LPARAM lParam);
    LRESULT HandleDestroy();

private:
    HWND m_hProgmanWnd;
    HWND m_hShellDefView;
    HWND m_hSysListView;
    ULONG m_ulNotifyRegisterID;
};
