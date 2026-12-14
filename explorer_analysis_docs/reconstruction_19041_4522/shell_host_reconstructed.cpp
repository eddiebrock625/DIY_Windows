// High-level reconstruction of start/CRT/WinMain Shell-host path.
// Address source: start 0x1400A2940, CRT wrapper 0x1400A27C0,
// WinMain 0x140023350, desktop wrapper 0x140087568.

#include "private_api_contracts.h"

namespace Explorer19041 {

enum class ProcessMode : unsigned {
    NormalFolderInvocation = 2,
    ShellHost = 3, // FACT: this branch creates desktop and enters desktop loop.
    ComFactory = 4,
    OpenDefaultExplorerWindow = 5, // FACT: opens shell:::{52205fd8-5dfb-447d-801a-d0b52f2e83e1}.
    ControlPanelExplorerHostFactory = 6,
};

struct ShellStartupFlags {
    unsigned packed;
};

ShellStartupFlags ReadShellStartupFlags(); // sub_1400AA7A8
bool ShellOrProxyDesktopAlreadyExists();   // sub_1400AA950
void* GetEmbeddedDesktopTrayInterface(); // global Tray singleton +0xA8 = 0x1404348C8
void InitializeTaskbarAndTrayGraph();
void ShutdownTaskbarAndTrayGraph();

ProcessMode ParseProcessMode(PCWSTR commandTail, HANDLE* ownershipMutex)
{
    // Reconstructed from sub_1400AA63C @ 0x1400AA63C.
    ProcessMode mode = ProcessMode::NormalFolderInvocation;
    ShellStartupFlags startup = ReadShellStartupFlags();

    if ((startup.packed & 0xFF000000) != 0) {
        const bool requestShellHost =
            (startup.packed & 0x00FF0000) != 0 ||
            (startup.packed & 0x000000FF) != 0 ||
            AdditionalShellStartupCondition(); // sub_1400AA8DC

        if (requestShellHost) {
            if (ShellOrProxyDesktopAlreadyExists() || IsOS(0x1E))
                return ProcessMode::OpenDefaultExplorerWindow;

            HANDLE mutex = CreateMutexW(nullptr, FALSE, L"Local\\ExplorerIsShellMutex");
            if (mutex)
                WaitForSingleObject(mutex, INFINITE);
            *ownershipMutex = mutex;

            if (ShellOrProxyDesktopAlreadyExists())
                return ProcessMode::OpenDefaultExplorerWindow;

            return ProcessMode::ShellHost;
        }
        return mode;
    }

    ParsedFolderCommand parsed{};
    if (ParseFolderCommandLine(commandTail, &parsed)) {
        // Registry-confirmed local-server class:
        // CLSID_ControlPanelProcessExplorerHost.
        constexpr GUID controlPanelFactory =
            {0x5BD95610, 0x9434, 0x43C2, {0x88,0x6C,0x57,0x85,0x2C,0xC8,0xA1,0x20}};
        if (IsEqualGUID(parsed.factoryId, controlPanelFactory))
            mode = ProcessMode::ControlPanelExplorerHostFactory;
        else if (!IsEqualGUID(parsed.factoryId, GUID_NULL))
            mode = ProcessMode::ComFactory;
        ILFree(parsed.target);
    }
    return mode;
}

HRESULT InitializeExplorerComApartment()
{
    // FACT: sub_140025F44. First tries COINIT_APARTMENTTHREADED |
    // COINIT_DISABLE_OLE1DDE (6), then COINIT_MULTITHREADED (4) after
    // RPC_E_CHANGED_MODE. S_FALSE is normalized to S_OK.
    HRESULT hr = CoInitializeEx(nullptr, 6);
    if (hr == S_FALSE)
        return S_OK;
    if (hr == RPC_E_CHANGED_MODE) {
        hr = CoInitializeEx(nullptr, 4);
        if (hr == S_FALSE)
            return S_OK;
        if (hr == RPC_E_CHANGED_MODE)
            return S_FALSE;
    }
    return hr;
}

void* CreateDesktopObjectIfRequired()
{
    // FACT: sub_140087568 calls this only if shell state permits and no desktop
    // object already exists. sub_140087628 first initializes tray.cpp state,
    // installs callback sub_14008EBA0 and starts pfnThreadProc with SHCreateThread.
    return PrivateApi::SHCreateDesktopFn(/*SHELL32 #200*/)(GetEmbeddedDesktopTrayInterface());
}

int ReconstructedWinMain(HINSTANCE instance, int showCommand)
{
    SetCurrentProcessExplicitAppUserModelID(L"Microsoft.Windows.Explorer");
    SetErrorMode(0x4001); // FACT: preserve the exact binary value; bit 0x4000 is private/undocumented here.
    SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
    EnableMouseInPointer(FALSE);

    HANDLE ownershipMutex = nullptr;
    PCWSTR fullCommandLine = GetCommandLineW();
    PCWSTR commandTail = PathGetArgsW(fullCommandLine);
    ProcessMode mode = ParseProcessMode(commandTail, &ownershipMutex);

    // FACT: SHELL32 ordinal 899 receives the parsed mode and returns HRESULT.
    HRESULT shellInit = PrivateApi::AnalystInitializeExplorerModeFn(/*SHELL32 #899*/)(static_cast<unsigned>(mode));
    LogIfFailed(shellInit, "pcshell\\shell\\explorer\\initcab.cpp", 1312);

    if (mode != ProcessMode::ShellHost)
        return RouteNonShellInvocation(mode, commandTail, showCommand);

    PrivateApi::ShellDDEInitFn(/*SHELL32 #188*/)(TRUE);
    SetProcessShutdownParameters(3, 0);
    PeekMessageW(/* force creation of the thread message queue */);

    HRESULT comState = InitializeExplorerComApartment();
    HRESULT oleState = OleInitialize(nullptr);

    InitializeShellServicesAndTelemetry();
    InitializeTaskbarAndTrayGraph();
    HWINEVENTHOOK hook = SetWinEventHook(EVENT_SYSTEM_SWITCHSTART, EVENT_SYSTEM_SWITCHSTART,
                                         nullptr, pfnWinEventProc, 0, 0, 0);

    void* desktop = CreateDesktopObjectIfRequired();
    FinalizeShellStartup();

    if (ownershipMutex) {
        ReleaseMutex(ownershipMutex);
        CloseHandle(ownershipMutex);
    }

    if (desktop) {
        BroadcastShellReadyState();
        RegisterApplicationRestart(L"/LOADSAVEDWINDOWS", 0x80000008); // FACT: exact target value.
        PrivateApi::SHDesktopMessageLoopFn(/*SHELL32 #201*/)(desktop);
        ReleaseDesktopServices(desktop);
    }

    ShutdownTaskbarAndTrayGraph();
    if (SUCCEEDED(oleState))
        OleUninitialize();
    if (SUCCEEDED(comState))
        CoUninitialize();
    PrivateApi::ShellDDEInitFn(/*SHELL32 #188*/)(FALSE);
    UnhookWinEvent(hook);
    return 0;
}

} // namespace Explorer19041
