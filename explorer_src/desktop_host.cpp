/**
 * Windows explorer.exe Reconstructed Source Code
 * Component: Windows Desktop Host Manager Implementation
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#include "desktop_host.h"
#include <commctrl.h>

CDesktopWnd::CDesktopWnd()
    : m_hProgmanWnd(NULL), m_hShellDefView(NULL),
      m_hSysListView(NULL), m_ulNotifyRegisterID(0)
{}

CDesktopWnd::~CDesktopWnd() {
    if (m_ulNotifyRegisterID) {
        SHChangeNotification_Unregister(m_ulNotifyRegisterID);
    }
}

HWND CDesktopWnd::CreateDesktopWindow() {
    WNDCLASSEXW wc = { sizeof(WNDCLASSEXW) };
    wc.style = CS_DBLCLKS;
    wc.lpfnWndProc = CDesktopWnd::ProgmanWndProc;
    wc.hInstance = GetModuleHandle(NULL);
    wc.hCursor = LoadCursor(NULL, IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_BACKGROUND + 1);
    wc.lpszClassName = L"Progman";

    RegisterClassExW(&wc);

    int cxScreen = GetSystemMetrics(SM_CXSCREEN);
    int cyScreen = GetSystemMetrics(SM_CYSCREEN);

    m_hProgmanWnd = CreateWindowExW(
        0,
        L"Progman",
        L"Program Manager",
        WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
        0, 0, cxScreen, cyScreen,
        NULL, NULL, GetModuleHandle(NULL), this
    );

    return m_hProgmanWnd;
}

LRESULT CALLBACK CDesktopWnd::ProgmanWndProc(HWND hWnd, UINT uMsg, WPARAM wParam, LPARAM lParam) {
    CDesktopWnd* pDesktop = (CDesktopWnd*)GetWindowLongPtrW(hWnd, GWLP_USERDATA);

    if (uMsg == WM_NCCREATE) {
        CREATESTRUCT* pCS = (CREATESTRUCT*)lParam;
        pDesktop = (CDesktopWnd*)pCS->lpCreateParams;
        SetWindowLongPtrW(hWnd, GWLP_USERDATA, (LONG_PTR)pDesktop);
        pDesktop->m_hProgmanWnd = hWnd;
    }

    if (!pDesktop) return DefWindowProcW(hWnd, uMsg, wParam, lParam);

    switch (uMsg) {
    case WM_CREATE:
        return pDesktop->HandleCreate(hWnd);

    case WM_CONTEXTMENU:
        return pDesktop->HandleContextMenu((HWND)wParam, LOWORD(lParam), HIWORD(lParam));

    case WM_DESTROY:
        return pDesktop->HandleDestroy();
    }

    return DefWindowProcW(hWnd, uMsg, wParam, lParam);
}

LRESULT CDesktopWnd::HandleCreate(HWND hWnd) {
    InitializeDesktopIcons();
    return 0;
}

void CDesktopWnd::InitializeDesktopIcons() {
    PIDLIST_ABSOLUTE pidlDesktop = NULL;
    SHGetKnownFolderIDList(FOLDERID_Desktop, 0, NULL, &pidlDesktop);

    SHChangeNotifyEntry fsne = { pidlDesktop, TRUE };
    m_ulNotifyRegisterID = SHChangeNotifyRegister(
        m_hProgmanWnd,
        SHCNRF_InterruptLevel | SHCNRF_ShellLevel,
        SHCNE_ALLEVENTS,
        WM_USER + 100,
        1, &fsne
    );

    if (pidlDesktop) ExplorerShell::FreePidl(pidlDesktop);
}

void CDesktopWnd::RefreshWallpaper() {
    SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, NULL, SPIF_SENDCHANGE);
}

LRESULT CDesktopWnd::HandleContextMenu(HWND hWnd, int x, int y) {
    HMENU hMenu = CreatePopupMenu();
    AppendMenuW(hMenu, MF_STRING, 101, L"View");
    AppendMenuW(hMenu, MF_STRING, 102, L"Sort by");
    AppendMenuW(hMenu, MF_SEPARATOR, 0, NULL);
    AppendMenuW(hMenu, MF_STRING, 103, L"Refresh");
    AppendMenuW(hMenu, MF_SEPARATOR, 0, NULL);
    AppendMenuW(hMenu, MF_STRING, 104, L"New");
    AppendMenuW(hMenu, MF_SEPARATOR, 0, NULL);
    AppendMenuW(hMenu, MF_STRING, 105, L"Display settings");
    AppendMenuW(hMenu, MF_STRING, 106, L"Personalize");

    TrackPopupMenu(hMenu, TPM_RIGHTBUTTON | TPM_TOPALIGN, x, y, 0, m_hProgmanWnd, NULL);
    DestroyMenu(hMenu);
    return 0;
}

LRESULT CDesktopWnd::HandleDestroy() {
    return 0;
}
