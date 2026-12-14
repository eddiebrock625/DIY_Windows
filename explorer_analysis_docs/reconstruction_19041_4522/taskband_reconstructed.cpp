// Reconstruction of TaskBand initialization at 0x14002CB3C and paired cleanup
// at 0x1402ABD4C. Member names are analyst aliases derived from offsets.

#include "private_api_contracts.h"

namespace Explorer19041 {

struct TaskBandState {
    unsigned char unknown00[8];
    HWND trayWindow;                 // +0x008, FACT from API use
    unsigned char unknown10[0x98];
    DWORD shellHookMessage;          // +0x0AC (172)
    DWORD frostedWindowMessage;      // +0x0B0 (176)
    unsigned char unknownB4[0x5C];
    HTHEME theme;                    // +0x0D0 (208)
    IUnknown* iconContainer;         // +0x0E0 (224), HIGH
    IUnknown* componentE8;           // +0x0E8 (232)
    unsigned char unknownF0[0x28];
    IUnknown* service100;            // +0x100 (256)
    IUnknown* service108;            // +0x108 (264)
    unsigned char unknown110[8];
    ULONG changeNotifyA;             // +0x118 (280)
    ULONG changeNotifyB;             // +0x11C (284)
    unsigned char unknown120[0x18];
    IUnknown* taskListObject;         // +0x138 (312), HIGH
    IUnknown* taskBandObject;         // +0x140 (320), HIGH
    unsigned char unknown148[0x10];
    IUnknown* shellHookService;       // +0x160 (352), HIGH
    unsigned char remainder[0x198];
};

HRESULT InitializeTaskBand(TaskBandState* self)
{
    TraceScope trace("TaskBandInit");

    RegisterWindowMessageW(L"HardError");
    RegisterWindowMessageW(L"TaskbarButtonCreated");

    HRESULT hr = CreateTaskListObject(self, &self->taskListObject);
    if (FAILED(hr))
        return LogTaskBandFailure(hr, "taskband2.cpp", 3893);

    hr = CreateAndSiteTaskBandObject(self, self->taskListObject, &self->taskBandObject);
    if (FAILED(hr))
        return hr;

    IUnknown_SetSite(self->taskBandObject, AsTaskBandSite(self));
    RegisterTaskBandDropTarget(self->trayWindow, self->taskBandObject);
    SuspendTaskBandRedraw(self->taskBandObject);

    InitializeTaskListWindows(self);
    InitializeNotificationAndSecondaryComponents(self);
    CreateShellHookService(self, &self->shellHookService);

    self->shellHookMessage = RegisterWindowMessageW(L"SHELLHOOK");
    AttachShellHookSink(self);

    // FACT: private Shell32 contract, not RegisterShellHookWindow.
    PrivateApi::RegisterShellHookFn(/*SHELL32 #181*/)(self->trayWindow, 3);

    self->frostedWindowMessage = RegisterWindowMessageW(L"SysFrostedWindow");
    RegisterTaskBandChangeNotifications(self);
    SetLocalizedTaskbarWindowText(self);
    ResumeTaskBandRedraw(self->taskBandObject);
    return S_OK;
}

void ShutdownTaskBand(TaskBandState* self)
{
    StopImmersiveShellBridge(self);
    ReleaseTaskBandAuxiliaryServices(self);

    if (self->changeNotifyA)
        SHChangeNotifyDeregister(self->changeNotifyA);
    if (self->changeNotifyB)
        SHChangeNotifyDeregister(self->changeNotifyB);

    DetachShellHookSink(self);
    PrivateApi::RegisterShellHookFn(/*SHELL32 #181*/)(self->trayWindow, 0);

    if (self->theme) {
        CloseThemeData(self->theme);
        self->theme = nullptr;
    }

    ReleaseTaskBandNotificationServices(self);
    RevokeDragDrop(self->trayWindow);
    self->trayWindow = nullptr;

    IUnknown_SetSite(self->taskBandObject, nullptr);
    SafeRelease(self->taskBandObject);
    SafeRelease(self->taskListObject);
}

void DelayedInitializeTaskBand(TaskBandState* self, void* startupContext)
{
    // HIGH: sub_14002BF38, trace name "TaskBandDelayedInit",
    // taskband2.cpp diagnostic lines 4144 and 4232-4237.
    TraceScope trace("TaskBandDelayedInit");

    InitializeFeatureControlledShellComponents(self);

    // Builds the icon-container COM object, configures it with taskbar sizing/
    // orientation state, invokes Shell32 #906, then sets thread flags.
    InitializeTaskbarIconContainer(self); // sub_14002B8E8

    SetByteAtOffset(self, 361, true);
    InitializeTaskBandDelayedServices(self); // sub_14002BE94
    RefreshTaskBandState(self, true);

    // Existing windows are enumerated so the task list catches applications that
    // predate TaskBand initialization. The callback filters window bands and
    // immersive/Shell-managed windows.
    EnumWindows(reinterpret_cast<WNDENUMPROC>(0x140060830), reinterpret_cast<LPARAM>(self));

    InitializeTaskBandObjectGraph(self);
    ConnectOptionalServicesAtOffsets400Through440(self, startupContext);
    InitializeSecondaryTaskbarsAndTrayFeatures(self);

    SHChangeNotifyEntry allRoots{};
    allRoots.pidl = nullptr;
    allRoots.fRecursive = FALSE;
    self->changeNotifyA = SHChangeNotifyRegister(
        self->trayWindow,
        0x8002,
        0x0C008000,
        0x43A,
        1,
        &allRoots);

    PIDLIST_ABSOLUTE knownFolder = nullptr;
    if (SUCCEEDED(SHGetKnownFolderIDList(InternalTaskbandKnownFolderId(), 0x4000,
                                         nullptr, &knownFolder))) {
        SHChangeNotifyEntry oneFolder{knownFolder, FALSE};
        self->changeNotifyB = SHChangeNotifyRegister(
            self->trayWindow,
            0x8002,
            0x2000,
            0x43A,
            1,
            &oneFolder);
    }

    InitializeTaskbarNotificationConsumers(self);
    CreateAndStartServiceAtOffset696(self, startupContext);
    ApplyFinalTaskBandState(self);
    CoTaskMemFree(knownFolder);
}

void HandleTaskBandSettingsChange(TaskBandState* self,
                                  UINT source,
                                  PCWSTR settingName,
                                  bool asynchronous)
{
    // Reconstructed from sub_140033100. The private TaskBand interface is first
    // notified with operation 26 for every settings change.
    NotifyTaskBandInterface(self, 26, source, settingName);

    if (source == 42 || (source == 0 && (!settingName || !_wcsicmp(settingName, L"WindowMetrics")))) {
        if (asynchronous)
            PostMessageW(self->trayWindow, 0x433, 0, 0);
        else
            RecalculateTaskBandMetrics(self);
    }

    ApplyTaskBandFeatureSetting(self, source, settingName);

    if (settingName && !_wcsicmp(settingName, L"SettingsCacheChangeMessage"))
        RefreshSettingsCacheDrivenState(self);

    if (IsTaskBandVisualSetting(26, settingName)) {
        RefreshTaskbarButtons(self);
        RefreshTaskbarGrouping(self);
        RefreshTaskBandTheme(self);
    }
}

} // namespace Explorer19041
