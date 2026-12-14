/**
 * Windows winlogon.exe Reconstructed Source Code
 * Component: SAS & LogonUI Process Manager
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#pragma once

#include "session_manager.h"

enum WL_SAS_TYPE {
    WL_SAS_NONE,
    WL_SAS_CTRL_ALT_DEL,
    WL_SAS_TIMEOUT,
    WL_SAS_LOGOFF
};

class CLogonUIHost {
public:
    CLogonUIHost(CSessionManager* pSessionMgr);
    ~CLogonUIHost();

    BOOL RegisterSASNotification();
    BOOL UnregisterSASNotification();

    BOOL LaunchLogonUI();
    BOOL TerminateLogonUI();

    BOOL AuthenticateUser(LPCWSTR pszUsername, LPCWSTR pszDomain, LPCWSTR pszPassword, HANDLE* phUserToken);

private:
    CSessionManager* m_pSessionMgr;
    PROCESS_INFORMATION m_piLogonUI;
    HWND m_hSASWindow;
};
