// Tray and thumbnail reconstruction from functions 0x14002E368, 0x14002E1F8,
// 0x140085064 and 0x140346804.

#include "private_api_contracts.h"

namespace Explorer19041 {

ATOM RegisterPrimaryTaskbarClass(HINSTANCE instance)
{
    WNDCLASSW wc{};
    wc.style = CS_DBLCLKS;
    wc.lpfnWndProc = SharedShellWindowProcedure; // sub_14007DD80
    wc.cbWndExtra = sizeof(void*);
    wc.hInstance = instance;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    wc.hbrBackground = reinterpret_cast<HBRUSH>(COLOR_3DFACE + 1);
    wc.lpszClassName = L"Shell_TrayWnd";
    return RegisterClassW(&wc);
}

HWND CreatePrimaryTaskbar(TaskBandState* state)
{
    RegisterPrimaryTaskbarClass(GetModuleHandleW(nullptr));
    RegisterWindowMessageW(L"Enable Balloon Tip");
    RegisterWindowMessageW(L"ShowOnlyQuickLaunchDeskBand");

    DWORD exStyle = 0x180;
    if (IsRtlTaskbarLayout())
        exStyle = 0x400180;

    HWND window = CreateWindowExW(
        exStyle,
        L"Shell_TrayWnd",
        nullptr,
        0x82000000,
        0, 0, 0, 0,
        nullptr, nullptr,
        GetModuleHandleW(nullptr),
        state);
    FinalizeTaskbarCreation();
    return window;
}

HWND CreateTrayNotifyWindow(void* trayNotifyObject, HWND taskbar, HINSTANCE instance)
{
    RegisterClass(L"TrayNotifyWnd", SharedShellWindowProcedure, CS_DBLCLKS, sizeof(void*));
    RegisterClass(L"TrayShowDesktopButtonWClass", ShowDesktopButtonWndProc,
                  CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS, sizeof(void*));
    RegisterClass(L"TrayInputIndicatorWClass", SharedShellWindowProcedure,
                  CS_HREDRAW | CS_VREDRAW, sizeof(void*));

    return CreateWindowExW(0, L"TrayNotifyWnd", nullptr, 0x56000000,
                           0, 0, 0, 0, taskbar,
                           reinterpret_cast<HMENU>(0x12F), instance,
                           trayNotifyObject);
}

HRESULT CreateAltTabThumbnailWindow(
    const RECT& windowBounds,
    const RECT& sourceBounds,
    HWND sourceWindow,
    const RECT& sourceCrop,
    HINSTANCE instance,
    void** outputObject)
{
    *outputObject = nullptr;
    auto* state = AllocateThumbnailState();
    if (!state)
        return E_OUTOFMEMORY;

    HWND thumbnailWindow = PrivateApi::CreateWindowInBandFn(/*private ntuser API*/)(
        0x08080080,
        L"AltTabThumbnailWnd",
        nullptr,
        WS_POPUP,
        windowBounds.left,
        windowBounds.top,
        windowBounds.right - windowBounds.left,
        windowBounds.bottom - windowBounds.top,
        nullptr,
        nullptr,
        instance,
        state,
        6);
    if (!thumbnailWindow)
        return E_OUTOFMEMORY;

    HTHUMBNAIL thumbnail{};
    HRESULT hr = DwmRegisterThumbnail(thumbnailWindow, sourceWindow, &thumbnail);
    if (FAILED(hr))
        return DestroyThumbnailState(state, hr);

    DWM_THUMBNAIL_PROPERTIES properties{};
    properties.dwFlags = DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE;
    properties.rcSource = sourceCrop;
    properties.rcDestination = ComputeDestinationRect(windowBounds, sourceBounds, sourceCrop);
    properties.fVisible = TRUE;
    hr = DwmUpdateThumbnailProperties(thumbnail, &properties);
    if (FAILED(hr))
        return DestroyThumbnailState(state, hr);

    if (EqualRect(&windowBounds, &sourceBounds)) {
        SetLayeredWindowAttributes(thumbnailWindow, 0, 255, LWA_ALPHA | LWA_COLORKEY);
    } else {
        // FACT: SetWindowCompositionAttribute is used with attribute id 19.
        SetThumbnailCompositionAttribute(thumbnailWindow, 19);
    }

    DwmSetWindowAttribute(thumbnailWindow, 13, &TRUE, sizeof(BOOL));
    SetPropW(thumbnailWindow, L"NonRudeHWND", reinterpret_cast<HANDLE>(TRUE));
    ShowWindow(thumbnailWindow, SW_SHOWNOACTIVATE);
    *outputObject = state;
    return S_OK;
}

HRESULT CreateTaskbarIconicAppProxy(void* sourceObject, HWND* outputWindow)
{
    // FACT: sub_1402AF630. Dimensions come from an internal service when
    // available, otherwise from the primary monitor rectangle.
    *outputWindow = nullptr;
    SIZE dimensions = QueryIconicProxyDimensionsOrPrimaryMonitor(sourceObject);

    HWND window = PrivateApi::CreateWindowInBandFn(/*private ntuser API*/)(
        0x08200080,
        L"TaskbarIconicApp",
        L"",
        WS_POPUP,
        0, 0,
        dimensions.cx,
        dimensions.cy,
        nullptr,
        nullptr,
        GetModuleHandleW(nullptr),
        nullptr,
        8);
    if (!window)
        return HRESULT_FROM_WIN32(GetLastError());

    HRESULT hr = AttachSourceAppIdentityProperty(sourceObject, window);
    if (FAILED(hr)) {
        DestroyWindow(window);
        return hr;
    }

    BOOL enabled = TRUE;
    DwmSetWindowAttribute(window, 7, &enabled, sizeof(enabled));
    DwmSetWindowAttribute(window, 13, &enabled, sizeof(enabled));
    ShowWindow(window, SW_SHOWNA);
    *outputWindow = window;
    return S_OK;
}

HRESULT RegisterPrivateTaskbarThumbnail(void* thumbnailObject, HWND sourceWindow)
{
    // FACT: sub_1402DF4DC, taskband2\\thumbnail.cpp lines 308/317.
    HWND destination = ReadHwndAtOffset(thumbnailObject, 48);
    auto* handle = PointerAtOffset<HTHUMBNAIL>(thumbnailObject, 104);

    HRESULT hr = PrivateApi::DwmpRegisterThumbnailFn(/*dwmapi #124*/)(
        destination,
        sourceWindow,
        0,
        1,
        handle);
    if (FAILED(hr))
        return hr;

    DWM_THUMBNAIL_PROPERTIES properties{};
    properties.dwFlags = DWM_TNP_SOURCECLIENTAREAONLY;
    properties.fSourceClientAreaOnly = TRUE;
    RECT source{};
    if (TryGetThumbnailSourceRect(thumbnailObject, &source)) {
        properties.rcSource = source;
        properties.dwFlags |= DWM_TNP_RECTSOURCE;
    }
    return DwmUpdateThumbnailProperties(*handle, &properties);
}

} // namespace Explorer19041
