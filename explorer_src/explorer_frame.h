/**
 * Windows explorer.exe Reconstructed Source Code
 * Component: Explorer Main Frame Window (CabinetWClass / ExplorerWClass)
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#pragma once

#include "shell_integration.h"

class CExplorerFrame {
public:
    CExplorerFrame();
    ~CExplorerFrame();

    HWND CreateFrameWindow(HWND hParent, PCIDLIST_ABSOLUTE pidlTarget, int nShowCmd);
    static LRESULT CALLBACK FrameWndProc(HWND hWnd, UINT uMsg, WPARAM wParam, LPARAM lParam);

    HRESULT NavigateToFolder(PCIDLIST_ABSOLUTE pidlFolder);
    HRESULT RefreshView();

private:
    LRESULT HandleCreate(HWND hWnd, CREATESTRUCT* pCS);
    LRESULT HandleSize(UINT uType, int cx, int cy);
    LRESULT HandleCommand(WORD id, WORD code, HWND hCtrl);
    LRESULT HandleNotify(LPNMHDR pnmhdr);
    LRESULT HandleDestroy();

    HRESULT CreateBrowserControls(HWND hWnd);
    void LayoutComponents(int cx, int cy);

private:
    HWND m_hWnd;
    HWND m_hAddressBar;
    HWND m_hRebar;
    HWND m_hStatusBar;
    HWND m_hNavPane;
    
    IExplorerBrowser* m_pExplorerBrowser;
    IShellView* m_pActiveShellView;
    PIDLIST_ABSOLUTE m_pidlCurrent;
};
