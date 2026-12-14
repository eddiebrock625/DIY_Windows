/**
 * Windows explorer.exe Reconstructed Source Code
 * Component: Shell Integration & COM API Bindings
 * Platform: Windows x64 (MSVC / Windows SDK)
 */

#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif

#include <windows.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <shellapi.h>
#include <propkey.h>
#include <strsafe.h>

namespace ExplorerShell {

// COM Initialization helper
HRESULT InitializeExplorerCOM();
void UninitializeExplorerCOM();

// PIDL Helpers
PIDLIST_ABSOLUTE CreatePidlFromPath(LPCWSTR pszPath);
void FreePidl(PIDLIST_ABSOLUTE pidl);
HRESULT GetDisplayNameFromPidl(PCIDLIST_ABSOLUTE pidl, SIGDN sigdnName, LPWSTR* ppszName);

// Folder & Item Navigation
HRESULT OpenFolderAndSelectItem(LPCWSTR pszPath, LPCWSTR pszItemToSelect);
HRESULT BindToShellFolder(PCIDLIST_ABSOLUTE pidl, IShellFolder** ppFolder);

// Process Singleton & IPC
HWND FindRunningShellTrayWindow();
HRESULT SendOpenFolderMessageToShell(HWND hShellTray, PCIDLIST_ABSOLUTE pidl);

} // namespace ExplorerShell
