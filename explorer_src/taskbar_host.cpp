/**
 * Windows explorer.exe Reconstructed Source Code
 * Component: Taskbar Host & System Tray Manager Implementation
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#include "taskbar_host.h"

CTaskBand::CTaskBand()
    : m_hTrayWnd(NULL), m_hStartButton(NULL),
      m_hTaskSwWindow(NULL), m_hNotificationArea(NULL),
      m_uShellHookMsg(0)
{}

CTaskBand::~CTaskBand() {
    UnregisterShellHook();
}

HWND CTaskBand::CreateTaskbarWindow() {
    WNDCLASSEXW wc = { sizeof(WNDCLASSEXW) };
    wc.style = CS_DBLCLKS;
    wc.lpfnWndProc = CTaskBand::TrayWndProc;
    wc.hInstance = GetModuleHandle(NULL);
    wc.hCursor = LoadCursor(NULL, IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_3DFACE + 1);
    wc.lpszClassName = L"Shell_TrayWnd";

    RegisterClassExW(&wc);

    int cxScreen = GetSystemMetrics(SM_CXSCREEN);
    int cyScreen = GetSystemMetrics(SM_CYSCREEN);
    int taskbarHeight = 48;

    m_hTrayWnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_WINDOWEDGE | WS_EX_TOPMOST,
        L"Shell_TrayWnd",
        L"",
        WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
        0, cyScreen - taskbarHeight, cxScreen, taskbarHeight,
        NULL, NULL, GetModuleHandle(NULL), this
    );

    return m_hTrayWnd;
}

LRESULT CALLBACK CTaskBand::TrayWndProc(HWND hWnd, UINT uMsg, WPARAM wParam, LPARAM lParam) {
    CTaskBand* pTaskbar = (CTaskBand*)GetWindowLongPtrW(hWnd, GWLP_USERDATA);

    if (uMsg == WM_NCCREATE) {
        CREATESTRUCT* pCS = (CREATESTRUCT*)lParam;
        pTaskbar = (CTaskBand*)pCS->lpCreateParams;
        SetWindowLongPtrW(hWnd, GWLP_USERDATA, (LONG_PTR)pTaskbar);
        pTaskbar->m_hTrayWnd = hWnd;
    }

    if (!pTaskbar) return DefWindowProcW(hWnd, uMsg, wParam, lParam);

    if (uMsg == pTaskbar->m_uShellHookMsg) {
        return pTaskbar->HandleShellHookMessage(wParam, lParam);
    }

    switch (uMsg) {
    case WM_CREATE:
        return pTaskbar->HandleCreate(hWnd);

    case WM_COPYDATA:
        return pTaskbar->HandleCopyData((COPYDATASTRUCT*)lParam);

    case WM_DESTROY:
        return pTaskbar->HandleDestroy();
    }

    return DefWindowProcW(hWnd, uMsg, wParam, lParam);
}

LRESULT CTaskBand::HandleCreate(HWND hWnd) {
    RegisterShellHook();
    UINT uTaskbarCreatedMsg = RegisterWindowMessageW(L"TaskbarCreated");
    SendNotifyMessageW(HWND_BROADCAST, uTaskbarCreatedMsg, 0, 0);
    return 0;
}

void CTaskBand::RegisterShellHook() {
    m_uShellHookMsg = RegisterWindowMessageW(L"SHELLHOOK");
    RegisterShellHookWindow(m_hTrayWnd);
}

void CTaskBand::UnregisterShellHook() {
    if (m_hTrayWnd) {
        DeregisterShellHookWindow(m_hTrayWnd);
    }
}

LRESULT CTaskBand::HandleShellHookMessage(WPARAM wParam, LPARAM lParam) {
    return 0;
}

LRESULT CTaskBand::HandleCopyData(COPYDATASTRUCT* pCDS) {
    if (pCDS && pCDS->dwData == 0x5348454C) {
        ExplorerShell::OpenFolderAndSelectItem(L"C:\", NULL);
        return TRUE;
    }
    return FALSE;
}

LRESULT CTaskBand::HandleDestroy() {
    UnregisterShellHook();
    return 0;
}
