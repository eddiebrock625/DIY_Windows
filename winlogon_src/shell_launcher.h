/**
 * Windows winlogon.exe Reconstructed Source Code
 * Component: Shell Launcher & Watchdog (explorer.exe Interfacing)
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#pragma once

#include "session_manager.h"
#include <userenv.h>

class CShellLauncher {
public:
    CShellLauncher(CSessionManager* pSessionMgr);
    ~CShellLauncher();

    BOOL QueryShellRegistry(LPWSTR pszBuffer, DWORD cchBuffer);
    BOOL LaunchUserShell(HANDLE hUserToken);
    BOOL StartShellWatchdogThread(HANDLE hProcess);

    static DWORD WINAPI ShellWatchdogThreadProc(LPVOID lpParam);

    BOOL IsShellRunning() const { return m_hShellProcess != NULL; }
    HANDLE GetShellProcessHandle() const { return m_hShellProcess; }

private:
    CSessionManager* m_pSessionMgr;
    HANDLE m_hUserToken;
    HANDLE m_hShellProcess;
    HANDLE m_hWatchdogThread;
    BOOL m_bAutoRestartShell;
};
