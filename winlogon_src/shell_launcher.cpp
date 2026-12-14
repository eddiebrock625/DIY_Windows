/**
 * Windows winlogon.exe Reconstructed Source Code
 * Component: Shell Launcher Implementation (Launches explorer.exe)
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#include "shell_launcher.h"
#include <strsafe.h>

#pragma comment(lib, "userenv.lib")

CShellLauncher::CShellLauncher(CSessionManager* pSessionMgr)
    : m_pSessionMgr(pSessionMgr), m_hUserToken(NULL),
      m_hShellProcess(NULL), m_hWatchdogThread(NULL),
      m_bAutoRestartShell(TRUE)
{}

CShellLauncher::~CShellLauncher() {
    if (m_hShellProcess) CloseHandle(m_hShellProcess);
    if (m_hWatchdogThread) CloseHandle(m_hWatchdogThread);
}

BOOL CShellLauncher::QueryShellRegistry(LPWSTR pszBuffer, DWORD cchBuffer) {
    if (!pszBuffer || cchBuffer == 0) return FALSE;

    HKEY hKey = NULL;
    LONG lRes = RegOpenKeyExW(
        HKEY_LOCAL_MACHINE,
        L"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon",
        0, KEY_READ, &hKey
    );

    if (lRes == ERROR_SUCCESS) {
        DWORD dwType = 0, cbData = cchBuffer * sizeof(WCHAR);
        lRes = RegQueryValueExW(hKey, L"Shell", NULL, &dwType, (LPBYTE)pszBuffer, &cbData);
        RegCloseKey(hKey);
    }

    if (lRes != ERROR_SUCCESS || !*pszBuffer) {
        // Fallback default Windows shell executable
        StringCchCopyW(pszBuffer, cchBuffer, L"explorer.exe");
    }

    return TRUE;
}

BOOL CShellLauncher::LaunchUserShell(HANDLE hUserToken) {
    if (!hUserToken) return FALSE;
    m_hUserToken = hUserToken;

    WCHAR szShellCmd[MAX_PATH];
    QueryShellRegistry(szShellCmd, MAX_PATH);

    // 1. Create Environment Block for logged-in user session
    LPVOID pEnvBlock = NULL;
    if (!CreateEnvironmentBlock(&pEnvBlock, hUserToken, TRUE)) {
        pEnvBlock = NULL;
    }

    // 2. Prepare STARTUPINFO targeting interactive desktop Winsta0\Default
    STARTUPINFOW si = { sizeof(si) };
    si.lpDesktop = (LPWSTR)L"Winsta0\\Default";
    si.dwFlags = STARTF_USESHOWWINDOW;
    si.wShowWindow = SW_SHOW;

    PROCESS_INFORMATION pi = { 0 };

    // 3. Switch Session Desktop to Default before launching Shell
    m_pSessionMgr->SwitchToDesktop(m_pSessionMgr->GetDefaultDesktop());

    // 4. Execute explorer.exe under logged-in user token
    BOOL bCreated = CreateProcessAsUserW(
        hUserToken,
        NULL,           // Application Name
        szShellCmd,     // Command Line ("explorer.exe")
        NULL, NULL,     // Process/Thread Security Attributes
        FALSE,          // Inherit Handles
        NORMAL_PRIORITY_CLASS | CREATE_UNICODE_ENVIRONMENT,
        pEnvBlock,      // User Environment Block
        NULL,           // Current Directory
        &si, &pi
    );

    if (pEnvBlock) {
        DestroyEnvironmentBlock(pEnvBlock);
    }

    if (bCreated) {
        m_hShellProcess = pi.hProcess;
        CloseHandle(pi.hThread);

        // Start Watchdog Thread to monitor explorer.exe process lifetime
        StartShellWatchdogThread(m_hShellProcess);
    }

    return bCreated;
}

BOOL CShellLauncher::StartShellWatchdogThread(HANDLE hProcess) {
    if (!hProcess) return FALSE;
    m_hWatchdogThread = CreateThread(
        NULL, 0,
        CShellLauncher::ShellWatchdogThreadProc,
        this, 0, NULL
    );
    return (m_hWatchdogThread != NULL);
}

DWORD WINAPI CShellLauncher::ShellWatchdogThreadProc(LPVOID lpParam) {
    CShellLauncher* pLauncher = (CShellLauncher*)lpParam;
    if (!pLauncher || !pLauncher->m_hShellProcess) return 1;

    // Wait for explorer.exe process to exit
    WaitForSingleObject(pLauncher->m_hShellProcess, INFINITE);

    DWORD dwExitCode = 0;
    GetExitCodeProcess(pLauncher->m_hShellProcess, &dwExitCode);

    // If explorer.exe crashed unexpectedly and AutoRestartShell is enabled, restart shell
    if (pLauncher->m_bAutoRestartShell && pLauncher->m_hUserToken) {
        Sleep(1000); // Backoff before restart
        pLauncher->LaunchUserShell(pLauncher->m_hUserToken);
    }

    return 0;
}
