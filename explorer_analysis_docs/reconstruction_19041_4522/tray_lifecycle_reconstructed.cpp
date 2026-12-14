// Shell_TrayWnd creation/destruction and selected private-message handlers.
// Recovered from round-9 functions. Analysis pseudocode, not build-ready.

#include "private_api_contracts.h"

namespace Explorer19041 {

LRESULT OnShellTrayCreate(TrayHostState* self)
{
    // sub_1400932D0 @ 0x1400932D0
    self->shutdownPhase = 0;                  // +0x1B0 / 432
    SetPrimaryTrayWindowGlobal(self->trayWindow);
    self->desktopWindowDuringShutdown = self->trayWindow; // +0x318 / 792

    InitializeTrayMonitorState();             // sub_140063C84
    self->audioHidState = AudioHIDInitialize(self->trayWindow); // +0x100

    NONCLIENTMETRICSW metrics{};
    metrics.cbSize = 20; // exact target behavior for the two SPI calls
    SystemParametersInfoW(0x2B, 20, &metrics, 0);
    SetTargetShellUiMetricBit(metrics, 8);
    SystemParametersInfoW(0x2C, 20, &metrics, 0);

    self->logoffUserMessage = RegisterWindowMessageW(L"Logoff User"); // +0x190
    RefreshSessionDependentTrayState();       // sub_1400933DC

    if (!self->windowLifecycleHelper)          // +0x120 / 288
        self->windowLifecycleHelper = AllocateWindowLifecycleHelper(24);
    if (!self->windowLifecycleHelper)
        return -1;
    return InvokeCoordinator(self->startupCoordinator, 0x30);
}

LRESULT OnShellTrayDestroy(TrayHostState* self)
{
    // sub_140251864 @ 0x140251864
    DestroyDelayedTrayState(self);            // object +0x270
    SafeRelease(self->delayedTrayInterface);  // +0x278
    self->shutdownPhase = 1;

    DetachTaskBandService(self->taskBandService, 3);
    SafeRelease(self->taskBandService);

    RemovePropW(self->trayWindow, L"TaskbarDPI_AllTaskbars");
    RemovePropW(self->trayWindow, L"TaskbarDPI_NotificationArea");
    RemovePropW(self->trayWindow, L"TaskbarDPI_Deskband");
    RemovePropW(self->trayWindow, L"AllowConsentToStealFocus");
    RemovePropW(self->trayWindow, L"TaskbarMonitor");

    RestoreShellUiMetrics();
    if (self->audioHidState)
        AudioHIDShutdown();

    AppResolver_1(nullptr, nullptr, 1);
    for (int id = 500; id < 590; ++id)
        UnregisterHotKey(self->trayWindow, id);

    if (self->shellChangeRegistration) {
        SHChangeNotifyDeregister(self->shellChangeRegistration);
        self->shellChangeRegistration = 0;
    }

    DetachAndReleaseInternalTrayService(self);
    SafeRelease(self->auxiliaryService);
    SafeRelease(self->immersiveShellService); // cached object at +0x1F8
    DestroyRemainingTrayResources(self);
    InvokeCoordinator(self->startupCoordinator, 0x50);

    PostQuitMessage(0);
    DeleteCriticalSection(&self->criticalSection);
    SetPrimaryTrayWindowGlobal(nullptr);
    return 0;
}

HRESULT HandleSharedTrayMessage(TrayHostState* self,
                                HANDLE sharedBlock,
                                DWORD ownerProcessId)
{
    // Private message 0x4EE, sub_140065A4C. This is a second concrete user of
    // the SHCORE #184/#186/#187 shared-block lifecycle besides /IDLIST.
    const void* data = PrivateApi::AnalystLockSharedBlockFn(/*#184*/)(
        sharedBlock, ownerProcessId);
    if (!data)
        return E_FAIL;

    HRESULT hr = E_FAIL;
    if (self->sharedMessageConsumer) {
        const DWORD embeddedValue = *reinterpret_cast<const DWORD*>(
            static_cast<const unsigned char*>(data) + 16);
        hr = InvokeSharedMessageConsumer(self->sharedMessageConsumer,
                                         data, 2, embeddedValue, nullptr, nullptr);
    }
    PrivateApi::AnalystUnlockSharedBlockFn(/*#186*/)(data);
    PrivateApi::AnalystFreeSharedBlockFn(/*#187*/)(sharedBlock, ownerProcessId);
    return hr;
}

} // namespace Explorer19041
