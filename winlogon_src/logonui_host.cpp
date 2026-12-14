/**
 * Windows winlogon.exe Reconstructed Source Code
 * Component: SAS & LogonUI Process Manager Implementation
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#include "logonui_host.h"
#include <strsafe.h>

CLogonUIHost::CLogonUIHost(CSessionManager* pSessionMgr)
    : m_pSessionMgr(pSessionMgr), m_hSASWindow(NULL)
{
    ZeroMemory(&m_piLogonUI, sizeof(m_piLogonUI));
}

CLogonUIHost::~CLogonUIHost() {
    TerminateLogonUI();
    UnregisterSASNotification();
}

BOOL CLogonUIHost::RegisterSASNotification() {
    // Register Ctrl+Alt+Del SAS hotkey on Winlogon desktop
    m_hSASWindow = CreateWindowExW(
        0, L"STATIC", L"WinlogonSAS",
        WS_POPUP, 0, 0, 0, 0,
        NULL, NULL, GetModuleHandle(NULL), NULL
    );
    if (!m_hSASWindow) return FALSE;

    return RegisterHotKey(m_hSASWindow, 100, MOD_CONTROL | MOD_ALT, VK_DELETE);
}

BOOL CLogonUIHost::UnregisterSASNotification() {
    if (m_hSASWindow) {
        UnregisterHotKey(m_hSASWindow, 100);
        DestroyWindow(m_hSASWindow);
        m_hSASWindow = NULL;
    }
    return TRUE;
}

BOOL CLogonUIHost::LaunchLogonUI() {
    if (m_piLogonUI.hProcess) {
        return TRUE; // LogonUI already running
    }

    WCHAR szLogonUIPath[MAX_PATH];
    GetSystemDirectoryW(szLogonUIPath, MAX_PATH);
    StringCchCatW(szLogonUIPath, MAX_PATH, L"\\LogonUI.exe");

    STARTUPINFOW si = { sizeof(si) };
    si.lpDesktop = (LPWSTR)L"Winsta0\\Winlogon";

    m_pSessionMgr->SwitchToDesktop(m_pSessionMgr->GetWinlogonDesktop());

    BOOL bSuccess = CreateProcessW(
        NULL, szLogonUIPath, NULL, NULL, FALSE,
        CREATE_SUSPENDED | HIGH_PRIORITY_CLASS,
        NULL, NULL, &si, &m_piLogonUI
    );

    if (bSuccess) {
        ResumeThread(m_piLogonUI.hThread);
    }
    return bSuccess;
}

BOOL CLogonUIHost::TerminateLogonUI() {
    if (m_piLogonUI.hProcess) {
        TerminateProcess(m_piLogonUI.hProcess, 0);
        CloseHandle(m_piLogonUI.hThread);
        CloseHandle(m_piLogonUI.hProcess);
        ZeroMemory(&m_piLogonUI, sizeof(m_piLogonUI));
    }
    return TRUE;
}

BOOL CLogonUIHost::AuthenticateUser(
    LPCWSTR pszUsername, LPCWSTR pszDomain, LPCWSTR pszPassword, HANDLE* phUserToken
) {
    if (!phUserToken) return FALSE;
    *phUserToken = NULL;

    // Call LSA / LogonUserW to authenticate credentials
    return LogonUserW(
        pszUsername, pszDomain, pszPassword,
        LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT,
        phUserToken
    );
}
