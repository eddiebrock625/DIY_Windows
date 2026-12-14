/**
 * Windows winlogon.exe Reconstructed Source Code
 * Component: Session Manager, WindowStation & Desktop Management
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif

#include <windows.h>
#include <wtsapi32.h>

enum WL_SESSION_STATE {
    WL_STATE_INIT,
    WL_STATE_LOGON_SCREEN,
    WL_STATE_AUTHENTICATING,
    WL_STATE_LOGGED_IN,
    WL_STATE_LOCKED,
    WL_STATE_LOGGING_OFF
};

class CSessionManager {
public:
    CSessionManager();
    ~CSessionManager();

    BOOL InitializeSession(DWORD dwSessionId);
    BOOL CreateDesktops();
    BOOL SwitchToDesktop(HDESK hDeskTarget);
    
    WL_SESSION_STATE GetState() const { return m_eState; }
    void SetState(WL_SESSION_STATE state) { m_eState = state; }

    HWINSTA GetWinSta0() const { return m_hWinSta0; }
    HDESK GetWinlogonDesktop() const { return m_hDeskWinlogon; }
    HDESK GetDefaultDesktop() const { return m_hDeskDefault; }

private:
    DWORD m_dwSessionId;
    WL_SESSION_STATE m_eState;

    HWINSTA m_hWinSta0;
    HDESK m_hDeskWinlogon; // Winsta0 Winlogon
    HDESK m_hDeskDefault;  // Winsta0 Default
};
