/**
 * Windows explorer.exe Reconstructed Source Code
 * Component: Explorer Main Frame Window Implementation
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#include "explorer_frame.h"
#include <commctrl.h>

#define IDC_ADDRESSBAR  1001
#define IDC_NAV_PANE    1002
#define IDC_SHELL_VIEW  1003
#define IDC_STATUSBAR   1004

CExplorerFrame::CExplorerFrame()
    : m_hWnd(NULL), m_hAddressBar(NULL), m_hRebar(NULL),
      m_hStatusBar(NULL), m_hNavPane(NULL),
      m_pExplorerBrowser(NULL), m_pActiveShellView(NULL),
      m_pidlCurrent(NULL)
{}

CExplorerFrame::~CExplorerFrame() {
    if (m_pExplorerBrowser) {
        m_pExplorerBrowser->Destroy();
        m_pExplorerBrowser->Release();
        m_pExplorerBrowser = NULL;
    }
    if (m_pActiveShellView) {
        m_pActiveShellView->Release();
        m_pActiveShellView = NULL;
    }
    if (m_pidlCurrent) {
        ExplorerShell::FreePidl(m_pidlCurrent);
        m_pidlCurrent = NULL;
    }
}

HWND CExplorerFrame::CreateFrameWindow(HWND hParent, PCIDLIST_ABSOLUTE pidlTarget, int nShowCmd) {
    WNDCLASSEXW wc = { sizeof(WNDCLASSEXW) };
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = CExplorerFrame::FrameWndProc;
    wc.hInstance = GetModuleHandle(NULL);
    wc.hIcon = LoadIcon(GetModuleHandle(NULL), MAKEINTRESOURCE(100));
    wc.hCursor = LoadCursor(NULL, IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    wc.lpszClassName = L"CabinetWClass";

    RegisterClassExW(&wc);

    if (pidlTarget) {
        m_pidlCurrent = ILClone(pidlTarget);
    } else {
        SHGetKnownFolderIDList(FOLDERID_Desktop, 0, NULL, &m_pidlCurrent);
    }

    LPWSTR pszTitle = NULL;
    ExplorerShell::GetDisplayNameFromPidl(m_pidlCurrent, SIGDN_NORMALDISPLAY, &pszTitle);

    m_hWnd = CreateWindowExW(
        WS_EX_WINDOWEDGE | WS_EX_ACCEPTFILES,
        L"CabinetWClass",
        pszTitle ? pszTitle : L"File Explorer",
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
        CW_USEDEFAULT, CW_USEDEFAULT, 1024, 720,
        hParent, NULL, GetModuleHandle(NULL), this
    );

    if (pszTitle) CoTaskMemFree(pszTitle);

    if (m_hWnd) {
        ShowWindow(m_hWnd, nShowCmd);
        UpdateWindow(m_hWnd);
    }

    return m_hWnd;
}

LRESULT CALLBACK CExplorerFrame::FrameWndProc(HWND hWnd, UINT uMsg, WPARAM wParam, LPARAM lParam) {
    CExplorerFrame* pFrame = (CExplorerFrame*)GetWindowLongPtrW(hWnd, GWLP_USERDATA);

    if (uMsg == WM_NCCREATE) {
        CREATESTRUCT* pCS = (CREATESTRUCT*)lParam;
        pFrame = (CExplorerFrame*)pCS->lpCreateParams;
        SetWindowLongPtrW(hWnd, GWLP_USERDATA, (LONG_PTR)pFrame);
        pFrame->m_hWnd = hWnd;
    }

    if (!pFrame) return DefWindowProcW(hWnd, uMsg, wParam, lParam);

    switch (uMsg) {
    case WM_CREATE:
        return pFrame->HandleCreate(hWnd, (CREATESTRUCT*)lParam);

    case WM_SIZE:
        return pFrame->HandleSize((UINT)wParam, LOWORD(lParam), HIWORD(lParam));

    case WM_COMMAND:
        return pFrame->HandleCommand(LOWORD(wParam), HIWORD(wParam), (HWND)lParam);

    case WM_NOTIFY:
        return pFrame->HandleNotify((LPNMHDR)lParam);

    case WM_DESTROY:
        return pFrame->HandleDestroy();
    }

    return DefWindowProcW(hWnd, uMsg, wParam, lParam);
}

LRESULT CExplorerFrame::HandleCreate(HWND hWnd, CREATESTRUCT* pCS) {
    CreateBrowserControls(hWnd);
    if (m_pidlCurrent) {
        NavigateToFolder(m_pidlCurrent);
    }
    return 0;
}

HRESULT CExplorerFrame::CreateBrowserControls(HWND hWnd) {
    HRESULT hr = CoCreateInstance(
        CLSID_ExplorerBrowser, NULL, CLSCTX_INPROC_SERVER,
        IID_PPV_ARGS(&m_pExplorerBrowser)
    );

    if (SUCCEEDED(hr)) {
        RECT rcClient;
        GetClientRect(hWnd, &rcClient);
        FOLDERSETTINGS fs = { FVF_DETAILS, FWF_AUTOARRANGE | FWF_SHOWSELALWAYS };
        hr = m_pExplorerBrowser->Initialize(hWnd, &rcClient, &fs);
    }

    return hr;
}

HRESULT CExplorerFrame::NavigateToFolder(PCIDLIST_ABSOLUTE pidlFolder) {
    if (!m_pExplorerBrowser || !pidlFolder) return E_FAIL;
    return m_pExplorerBrowser->BrowseToIDList(pidlFolder, SBSP_ABSOLUTE);
}

HRESULT CExplorerFrame::RefreshView() {
    if (!m_pExplorerBrowser) return E_FAIL;
    return m_pExplorerBrowser->Refresh();
}

LRESULT CExplorerFrame::HandleSize(UINT uType, int cx, int cy) {
    LayoutComponents(cx, cy);
    return 0;
}

void CExplorerFrame::LayoutComponents(int cx, int cy) {
    if (m_pExplorerBrowser) {
        RECT rcView = { 0, 40, cx, cy - 20 };
        m_pExplorerBrowser->SetRect(NULL, rcView);
    }
}

LRESULT CExplorerFrame::HandleCommand(WORD id, WORD code, HWND hCtrl) {
    return 0;
}

LRESULT CExplorerFrame::HandleNotify(LPNMHDR pnmhdr) {
    return 0;
}

LRESULT CExplorerFrame::HandleDestroy() {
    PostQuitMessage(0);
    return 0;
}
