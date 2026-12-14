// High-confidence reconstruction of TrayInit at 0x14002C5BC. The original
// Microsoft class and member names are unavailable; offset-based names below
// are analyst aliases.

#include "private_api_contracts.h"

namespace Explorer19041 {

// FACT: the process-global singleton is located at 0x140434820. The analyzed
// image initializes it through sub_1400A20DC -> sub_140015BCC(singleton).
constexpr uintptr_t kTrayHostSingletonAddress = 0x140434820;

struct TrayHostState {
    void* primaryWindowDispatchVtable;        // +0x000 -> 0x140374200
    HWND trayWindow;                         // +0x008, FACT
    void* interface10Vtable;                 // +0x010 -> 0x140374180
    void* messageFilterInterfaceVtable;      // +0x018 -> 0x140374150
    void* siteInterfaceVtable;               // +0x020 -> 0x1403741D8
    void* interface28Vtable;                 // +0x028 -> 0x1403741B8
    void* interface30Vtable;                 // +0x030 -> 0x140374110
    void* largeServiceInterfaceVtable;       // +0x038 -> 0x140373FE0
    void* interface40Vtable;                 // +0x040 -> 0x140374130
    unsigned char unknown048[0x60];
    void* desktopTrayInterfaceVtable;        // +0x0A8 -> 0x140373FA8
    TrayHostState* desktopTrayOwner;          // +0x0B0 -> this
    unsigned char unknown0B8[0x70];
    CRITICAL_SECTION criticalSection;        // +0x128 (296), FACT
    unsigned char unknown150[0xA0];
    IUnknown* shellService;                  // +0x1F0 (496), HIGH
    unsigned char unknown1F8[0x28];
    IMessageFilter* previousMessageFilter;   // +0x220 (544), FACT
    unsigned char unknown228[8];
    HPOWERNOTIFY powerNotification;          // +0x230 (560), FACT
    unsigned char unknown238[0x30];
    bool trayInitializationInProgress;       // +0x268 (616), FACT
    unsigned char unknown269[0xB7];
    IUnknown* startupCoordinator;            // +0x320 (800), HIGH
};

DWORD InitializeTrayHost(TrayHostState* self)
{
    // FACT: sub_14002C5B0 is a five-byte tail-jump callback thunk to this
    // function. It is supplied as SHCreateThread's initialization callback by
    // sub_140087628 and therefore runs on the new thread before pfnThreadProc.
    TraceScope trace("TrayInit");
    self->trayInitializationInProgress = true;

    const bool specialShellMode = IsSpecialShellMode(); // sub_140066D94
    const unsigned startupScenario = ReadTrayStartupScenario(); // sub_14001A060

    InitializeCriticalSection(&self->criticalSection);
    CoRegisterMessageFilter(
        reinterpret_cast<IMessageFilter*>(&self->messageFilterInterfaceVtable),
        &self->previousMessageFilter);

    // FACT: information class 8, one QWORD containing 1. The public SDK enum
    // does not describe this Explorer usage for the analyzed Windows build.
    ULONGLONG processPolicy = 1;
    SetProcessInformation(GetCurrentProcess(),
                          static_cast<PROCESS_INFORMATION_CLASS>(8),
                          &processPolicy,
                          sizeof(processPolicy));

    InvokeStartupCoordinator(self->startupCoordinator, 0x60);
    InitializeTrayPrerequisites();
    ConfigurePrivateUser32ShellBehavior(11, 0, 1000); // USER32 ordinal 2611

    CreatePrimaryTrayWindow(self); // sub_14002E1F8; creates Shell_TrayWnd

    // FACT: CLSID/IID are embedded records at 0x1403A9F30/0x1403A6E38.
    if (SUCCEEDED(CoCreateInstance(InternalTrayServiceClsid(), nullptr, 3,
                                   InternalTrayServiceIid(),
                                   reinterpret_cast<void**>(&self->shellService)))) {
        InvokeInternalTrayServiceAttach(self->shellService,
                                        &self->siteInterfaceVtable); // service vtable +0x40
    }

    self->powerNotification = RegisterPowerSettingNotification(
        self->trayWindow, InternalTrayPowerSettingGuid(), DEVICE_NOTIFY_WINDOW_HANDLE);

    InvokeStartupCoordinator(self->startupCoordinator, 0x68);
    if (!IsDeferredTrayInitializationEnabled())
        ContinueTrayInitialization(self, specialShellMode, startupScenario); // sub_14002D5F8

    self->trayInitializationInProgress = false;
    return 0;
}

DWORD TrayHostWorker(TrayHostState* self)
{
    // FACT: pfnThreadProc @ 0x14007A880. TrayInit has already completed on
    // this thread before this worker begins.
    SHChangeNotifyRegisterThread(SCNRT_ENABLE);
    if (self->trayWindow) {
        InitializeWorkerSideShellServices(self); // sub_14007B2B0
        RunTrayMessageAndServiceLoop(self);       // sub_14007A8F0
    }
    SHChangeNotifyRegisterThread(SCNRT_DISABLE);

    // Six process-global class factories are revoked after the worker loop.
    RevokeSixRegisteredShellClassObjects();
    CoRegisterMessageFilter(self->previousMessageFilter, nullptr);
    return 0;
}

void StartTrayHostThread(TrayHostState* singleton)
{
    // 0x282A = THREAD_REF | COINIT_STA | REF_COUNTED |
    //          OLEINITIALIZE | NOADDREFLIB.
    SHCreateThread(reinterpret_cast<LPTHREAD_START_ROUTINE>(TrayHostWorker),
                   singleton,
                   static_cast<SHCT_FLAGS>(0x282A),
                   reinterpret_cast<LPTHREAD_START_ROUTINE>(InitializeTrayHost));
}

TrayHostState* GetOrInitializeTrayHostSingleton()
{
    // HIGH: wrapper sub_1400A20DC. Round 7 follows the initializer body to
    // recover its primary and embedded-interface vtables.
    auto* singleton = reinterpret_cast<TrayHostState*>(kTrayHostSingletonAddress);
    InitializeTrayHostObjectLayout(singleton); // sub_140015BCC
    return singleton;
}

} // namespace Explorer19041
