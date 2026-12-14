// TaskBand enumeration and task-window object creation recovered from
// sub_140060830, sub_140061250 and sub_14004DF2C.

#include "private_api_contracts.h"

namespace Explorer19041 {

bool ShouldEnumerateTaskWindow(HWND window)
{
    if (GhostWindowFromHungWindow(window))
        return false;

    DWORD band = 0;
    if (!PrivateApi::GetWindowBandFn(/*private USER contract*/)(window, &band))
        return false;

    bool acceptedBand = ReadTaskBandAcceptanceTable(band);
    if (FeatureTreatMarkedWindowsAsNormal() && GetPropW(window, MAKEINTATOM(0xA920)))
        acceptedBand = true;

    // USER32 #2574 classifies Shell/immersive-managed windows. A window marked
    // with this named property is admitted through the normal-window path.
    if (!acceptedBand ||
        (PrivateUser32ClassifyWindow(window) &&
         !GetPropW(window, L"Microsoft.Windows.ShellManagedWindowAsNormalWindow")))
        return false;

    if (!PassesTaskWindowInternalFilter(window) || !IsWindowVisible(window))
        return false;

    LONG exStyle = GetWindowLongW(window, GWL_EXSTYLE);
    if (GetWindow(window, GW_OWNER) && !(exStyle & WS_EX_APPWINDOW))
        return false;
    if (exStyle & WS_EX_TOOLWINDOW)
        return false;
    return true;
}

BOOL CALLBACK AddExistingTaskWindow(HWND window, LPARAM taskBand)
{
    if (ShouldEnumerateTaskWindow(window) &&
        SUCCEEDED(EnsureTaskWindowObject(taskBand, window))) {
        UpdateOwnedWindowRelationships(taskBand, window); // sub_14004DF2C
    }
    return TRUE;
}

HRESULT EnsureTaskWindowObject(TaskBandState* self,
                               HWND window,
                               IUnknown** createdObject = nullptr,
                               void* callerContext = nullptr,
                               HWND relatedWindow = nullptr)
{
    // HIGH: sub_140061250. The detailed COM interfaces remain unnamed.
    if (!self->delayedInitializationComplete)
        return E_UNEXPECTED; // exact initial HRESULT 0x8000FFFF

    HWND representedWindow = IsGhostTaskWindow(window)
        ? HungWindowFromGhostWindow(window)
        : window;
    if (!representedWindow)
        return E_PENDING; // exact returned HRESULT 0x8000000A

    RemoveOrFindExistingTaskEntry(self, relatedWindow, window);
    IUnknown* taskObject = FindTaskObjectForWindow(self, window);
    if (!taskObject) {
        taskObject = CreateInternalTaskObject(self, window);
        if (!taskObject)
            return E_FAIL;
        IUnknown_SetSite(taskObject, self->taskObjectSite);
        AddTaskObjectToCollection(self, taskObject);
    }

    // A 104-byte multi-interface event/job record carries the represented
    // HWND, tray HWND, caller context and related HWND into a private service.
    void* record = AllocateTaskWindowRecord(104, representedWindow,
                                            self->trayWindow,
                                            callerContext, relatedWindow);
    HRESULT hr = SubmitTaskWindowRecord(self->taskWindowService, record,
                                        0x10000000);
    if (SUCCEEDED(hr) && createdObject)
        IUnknown_Set(createdObject, taskObject);
    SafeRelease(taskObject);
    return hr;
}

} // namespace Explorer19041
