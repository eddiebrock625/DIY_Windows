/**
 * Windows winlogon.exe Reconstructed Source Code
 * Component: Executable Entry Point & Session Lifecycle Manager (wWinMain)
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#include "session_manager.h"
#include "logonui_host.h"
#include "shell_launcher.h"

// Adjust Process Token Privileges (SeTcbPrivilege, SeAssignPrimaryTokenPrivilege)
BOOL EnableWinlogonPrivileges() {
    HANDLE hToken = NULL;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &hToken)) {
        return FALSE;
    }

    LPCWSTR szPrivileges[] = {
        SE_TCB_NAME,
        SE_ASSIGNPRIMARYTOKEN_NAME,
        SE_INCREASE_QUOTA_NAME,
        SE_SHUTDOWN_NAME,
        SE_DEBUG_NAME
    };

    for (int i = 0; i < 5; ++i) {
        TOKEN_PRIVILEGES tp = { 0 };
        tp.PrivilegeCount = 1;
        tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        LookupPrivilegeValueW(NULL, szPrivileges[i], &tp.Privileges[0].Luid);
        AdjustTokenPrivileges(hToken, FALSE, &tp, sizeof(tp), NULL, NULL);
    }

    CloseHandle(hToken);
    return TRUE;
}

int APIENTRY wWinMain(
    HINSTANCE hInstance,
    HINSTANCE hPrevInstance,
    PWSTR     lpCmdLine,
    int       nShowCmd
) {
    // 1. Enable System-level Privileges
    EnableWinlogonPrivileges();

    // 2. Initialize Session 1 (Interactive Console Session) Manager
    CSessionManager sessionMgr;
    if (!sessionMgr.InitializeSession(1)) {
        return 1;
    }

    // 3. Initialize LogonUI & SAS Handler
    CLogonUIHost logonUI(&sessionMgr);
    logonUI.RegisterSASNotification();

    // 4. Initialize Shell Launcher (explorer.exe Host Manager)
    CShellLauncher shellLauncher(&sessionMgr);

    sessionMgr.SetState(WL_STATE_LOGON_SCREEN);
    logonUI.LaunchLogonUI();

    // Main Winlogon Event Loop
    MSG msg;
    BOOL bLoggedOn = FALSE;
    HANDLE hUserToken = NULL;

    while (GetMessageW(&msg, NULL, 0, 0)) {
        if (msg.message == WM_HOTKEY && msg.wParam == 100) {
            // SAS (Ctrl+Alt+Del) Event Triggered
            if (sessionMgr.GetState() == WL_STATE_LOGON_SCREEN) {
                // Simulate successful LogonUI credential authentication
                sessionMgr.SetState(WL_STATE_AUTHENTICATING);
                
                // In production winlogon, token is retrieved from LSA / LogonUserW
                BOOL bAuth = logonUI.AuthenticateUser(L"User", L".", L"", &hUserToken);
                if (!bAuth) {
                    // Fallback to current token for simulation if standalone
                    OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &hUserToken);
                }

                if (hUserToken) {
                    logonUI.TerminateLogonUI();
                    sessionMgr.SetState(WL_STATE_LOGGED_IN);

                    // Launch Windows Desktop Shell (explorer.exe)
                    shellLauncher.LaunchUserShell(hUserToken);
                    bLoggedOn = TRUE;
                }
            }
        }

        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    if (hUserToken) CloseHandle(hUserToken);

    return (int)msg.wParam;
}
