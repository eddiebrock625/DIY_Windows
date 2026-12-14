/**
 * Windows explorer.exe Reconstructed Source Code
 * Component: Executable Entry Point & Shell Initialization (wWinMain)
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#include "shell_integration.h"
#include "explorer_frame.h"
#include "taskbar_host.h"
#include "desktop_host.h"
#include <shellapi.h>

enum EXPLORER_MODE {
    EXPLORER_MODE_NORMAL,
    EXPLORER_MODE_SHELL_HOST,
    EXPLORER_MODE_SEPARATE,
    EXPLORER_MODE_SELECT,
    EXPLORER_MODE_COM_FACTORY
};

struct EXPLORER_CMD_ARGS {
    EXPLORER_MODE mode;
    WCHAR szTargetPath[MAX_PATH];
    WCHAR szSelectItem[MAX_PATH];
    bool bNoUIView;
};

void ParseCommandLine(LPCWSTR lpCmdLine, EXPLORER_CMD_ARGS& args) {
    ZeroMemory(&args, sizeof(args));
    args.mode = EXPLORER_MODE_NORMAL;

    int nArgs = 0;
    LPWSTR* szArglist = CommandLineToArgvW(lpCmdLine, &nArgs);
    if (!szArglist) return;

    for (int i = 0; i < nArgs; ++i) {
        if (lstrcmpiW(szArglist[i], L"/separate") == 0) {
            args.mode = EXPLORER_MODE_SEPARATE;
        } else if (lstrcmpiW(szArglist[i], L"/nouiview") == 0) {
            args.bNoUIView = true;
        } else if (wcsnicmp(szArglist[i], L"/select,", 8) == 0) {
            args.mode = EXPLORER_MODE_SELECT;
            StringCchCopyW(args.szSelectItem, MAX_PATH, szArglist[i] + 8);
        } else if (szArglist[i][0] != L"/") {
            StringCchCopyW(args.szTargetPath, MAX_PATH, szArglist[i]);
        }
    }

    LocalFree(szArglist);
}

int APIENTRY wWinMain(
    HINSTANCE hInstance,
    HINSTANCE hPrevInstance,
    PWSTR     lpCmdLine,
    int       nShowCmd
) {
    HRESULT hr = ExplorerShell::InitializeExplorerCOM();
    if (FAILED(hr)) return 1;

    EXPLORER_CMD_ARGS cmdArgs;
    ParseCommandLine(lpCmdLine, cmdArgs);

    HWND hShellTray = ExplorerShell::FindRunningShellTrayWindow();
    if (!hShellTray) {
        cmdArgs.mode = EXPLORER_MODE_SHELL_HOST;
    }

    if (cmdArgs.mode == EXPLORER_MODE_SHELL_HOST) {
        CDesktopWnd desktopHost;
        HWND hDesktop = desktopHost.CreateDesktopWindow();

        CTaskBand taskbarHost;
        HWND hTaskbar = taskbarHost.CreateTaskbarWindow();

        MSG msg;
        while (GetMessageW(&msg, NULL, 0, 0)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        ExplorerShell::UninitializeExplorerCOM();
        return (int)msg.wParam;
    } else {
        if (hShellTray && cmdArgs.mode != EXPLORER_MODE_SEPARATE) {
            if (cmdArgs.szSelectItem[0] != 0) {
                ExplorerShell::OpenFolderAndSelectItem(cmdArgs.szSelectItem, cmdArgs.szSelectItem);
                ExplorerShell::UninitializeExplorerCOM();
                return 0;
            }
        }

        CExplorerFrame explorerFrame;
        PIDLIST_ABSOLUTE pidlTarget = NULL;

        if (cmdArgs.szTargetPath[0] != 0) {
            pidlTarget = ExplorerShell::CreatePidlFromPath(cmdArgs.szTargetPath);
        }

        HWND hFrame = explorerFrame.CreateFrameWindow(NULL, pidlTarget, nShowCmd);
        if (pidlTarget) ExplorerShell::FreePidl(pidlTarget);

        if (!hFrame) {
            ExplorerShell::UninitializeExplorerCOM();
            return 1;
        }

        MSG msg;
        while (GetMessageW(&msg, NULL, 0, 0)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        ExplorerShell::UninitializeExplorerCOM();
        return (int)msg.wParam;
    }
}
