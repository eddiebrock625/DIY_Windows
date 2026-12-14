/**
 * Windows winlogon.exe Reconstructed Source Code
 * Component: Session Manager Implementation
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#include "session_manager.h"

CSessionManager::CSessionManager()
    : m_dwSessionId(0), m_eState(WL_STATE_INIT),
      m_hWinSta0(NULL), m_hDeskWinlogon(NULL), m_hDeskDefault(NULL)
{}

CSessionManager::~CSessionManager() {
    if (m_hDeskWinlogon) CloseDesktop(m_hDeskWinlogon);
    if (m_hDeskDefault) CloseDesktop(m_hDeskDefault);
    if (m_hWinSta0) CloseWindowStation(m_hWinSta0);
}

BOOL CSessionManager::InitializeSession(DWORD dwSessionId) {
    m_dwSessionId = dwSessionId;
    return CreateDesktops();
}

BOOL CSessionManager::CreateDesktops() {
    m_hWinSta0 = OpenWindowStationW(L"WinSta0", FALSE, MAXIMUM_ALLOWED);
    if (!m_hWinSta0) {
        m_hWinSta0 = CreateWindowStationW(L"WinSta0", 0, MAXIMUM_ALLOWED, NULL);
    }
    if (m_hWinSta0) {
        SetProcessWindowStation(m_hWinSta0);
    }

    m_hDeskWinlogon = CreateDesktopW(
        L"Winlogon", NULL, NULL, 0,
        DESKTOP_CREATEWINDOW | DESKTOP_WRITEOBJECTS | DESKTOP_SWITCHDESKTOP |
        DESKTOP_READOBJECTS | DESKTOP_ENUMERATE | DESKTOP_HOOKCONTROL,
        NULL
    );

    m_hDeskDefault = CreateDesktopW(
        L"Default", NULL, NULL, 0,
        GENERIC_ALL,
        NULL
    );

    return (m_hDeskWinlogon != NULL && m_hDeskDefault != NULL);
}

BOOL CSessionManager::SwitchToDesktop(HDESK hDeskTarget) {
    if (!hDeskTarget) return FALSE;
    return SwitchDesktop(hDeskTarget);
}
