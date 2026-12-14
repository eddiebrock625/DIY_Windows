// Reconstructed common shell window dispatchers.
// Source functions: sub_14007DD80 and sub_1400806C0.

#include "private_api_contracts.h"

namespace Explorer19041 {

struct ShellWindowObject {
    virtual void AddRefForDispatch() = 0; // exact COM layout/name unresolved
    virtual void ReleaseAfterDispatch() = 0;
    virtual LRESULT WindowMessage(HWND, UINT, WPARAM, LPARAM) = 0;

    HWND window; // observed at object +8 for the common dispatcher
};

LRESULT CALLBACK SharedShellWindowProcedure(HWND window, UINT message, WPARAM wParam, LPARAM lParam)
{
    if (message == WM_NCCREATE) {
        auto* create = reinterpret_cast<CREATESTRUCTW*>(lParam);
        auto* object = static_cast<ShellWindowObject*>(create->lpCreateParams);
        if (!object)
            return FALSE;

        object->window = window;
        SetWindowLongPtrW(window, 0, reinterpret_cast<LONG_PTR>(object));
        return object->WindowMessage(window, message, wParam, lParam);
    }

    auto* object = reinterpret_cast<ShellWindowObject*>(GetWindowLongPtrW(window, 0));
    if (!object)
        return IsWindowUnicode(window)
            ? DefWindowProcW(window, message, wParam, lParam)
            : DefWindowProcA(window, message, wParam, lParam);

    object->AddRefForDispatch();
    LRESULT result = object->WindowMessage(window, message, wParam, lParam);

    if (message == WM_NCDESTROY) {
        SetWindowLongPtrW(window, 0, 0);
        object->window = nullptr;
    }

    object->ReleaseAfterDispatch();
    return result;
}

// The Show Desktop button uses the same ownership pattern, but dispatches through
// an embedded interface at object +0x18 and stores HWND at object +0x20.
LRESULT CALLBACK ShowDesktopButtonWindowProcedure(HWND window, UINT message, WPARAM wParam, LPARAM lParam)
{
    if (message == WM_NCCREATE) {
        auto* create = reinterpret_cast<CREATESTRUCTW*>(lParam);
        auto* object = static_cast<unsigned char*>(create->lpCreateParams);
        if (!object)
            return FALSE;
        *reinterpret_cast<HWND*>(object + 0x20) = window;
        SetWindowLongPtrW(window, 0, reinterpret_cast<LONG_PTR>(object));
        return DispatchEmbeddedShowDesktopInterface(object + 0x18, window, message, wParam, lParam);
    }

    auto* object = reinterpret_cast<unsigned char*>(GetWindowLongPtrW(window, 0));
    if (!object)
        return DefWindowProcW(window, message, wParam, lParam);

    AddRefShowDesktopObject(object); // sub_14015AA20
    LRESULT result = DispatchEmbeddedShowDesktopInterface(object + 0x18, window, message, wParam, lParam);
    if (message == WM_NCDESTROY) {
        SetWindowLongPtrW(window, 0, 0);
        *reinterpret_cast<HWND*>(object + 0x20) = nullptr;
    }
    ReleaseShowDesktopObject(object);
    return result;
}

} // namespace Explorer19041
