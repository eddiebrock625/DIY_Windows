#define UNICODE
#define _UNICODE
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX

#include <windows.h>
#include <objbase.h>
#include <oaidl.h>
#include <ocidl.h>
#include <shobjidl.h>
#include <wrl/client.h>

#include <atomic>
#include <cstdio>
#include <cwchar>
#include <thread>
#include <vector>

#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "uuid.lib")

using Microsoft::WRL::ComPtr;

namespace {

constexpr GUID kBackgroundCommandClsid{
    0x5d83b866, 0x674b, 0x49f8, {0xa2, 0xbd, 0xd6, 0x2e, 0x5c, 0xb0, 0x63, 0x16}};
constexpr GUID kUnknownClsid{
    0x2604fcb8, 0x11ad, 0x4618, {0xaa, 0x87, 0xc0, 0x5d, 0xe6, 0xa0, 0x6e, 0x93}};

using GetClassObject = HRESULT(__stdcall*)(REFCLSID, REFIID, void**);
using CanUnloadNow = HRESULT(__stdcall*)();

bool Check(bool condition, const wchar_t* message) {
    if (!condition) {
        fwprintf(stderr, L"FAIL: %ls\n", message);
        return false;
    }
    return true;
}

bool ExerciseOne(IClassFactory* factory) {
    ComPtr<IExplorerCommand> command;
    HRESULT result = factory->CreateInstance(nullptr, IID_PPV_ARGS(command.GetAddressOf()));
    if (FAILED(result) || !command) return false;

    if (command->GetTitle(nullptr, nullptr) != E_POINTER) return false;
    wchar_t* title = nullptr;
    result = command->GetTitle(nullptr, &title);
    const bool validTitle = SUCCEEDED(result) && title && wcscmp(title, L"按颜色排序当前文件夹") == 0;
    CoTaskMemFree(title);
    if (!validTitle) return false;

    EXPCMDSTATE state{};
    if (command->GetState(nullptr, FALSE, &state) != S_OK || state != ECS_ENABLED) return false;
    if (command->GetState(nullptr, FALSE, nullptr) != E_POINTER) return false;

    EXPCMDFLAGS flags{};
    if (command->GetFlags(&flags) != S_OK || flags != ECF_DEFAULT) return false;
    if (command->GetFlags(nullptr) != E_POINTER) return false;
    return true;
}

} // namespace

int wmain(int argumentCount, wchar_t** arguments) {
    const bool activationOnly = argumentCount == 2 && arguments && arguments[1] && wcscmp(arguments[1], L"--activate") == 0;
    const bool activationAndExecute = argumentCount == 2 && arguments && arguments[1] && wcscmp(arguments[1], L"--activate-execute") == 0;
    if (activationOnly || activationAndExecute) {
        const HRESULT initialized = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if (FAILED(initialized)) {
            fwprintf(stderr, L"CoInitializeEx failed: 0x%08X\n", static_cast<unsigned int>(initialized));
            return 10;
        }
        LARGE_INTEGER frequency{};
        LARGE_INTEGER started{};
        LARGE_INTEGER finished{};
        QueryPerformanceFrequency(&frequency);
        QueryPerformanceCounter(&started);
        ComPtr<IExplorerCommand> command;
        const HRESULT result = CoCreateInstance(
            kBackgroundCommandClsid, nullptr, CLSCTX_LOCAL_SERVER, IID_PPV_ARGS(command.GetAddressOf()));
        QueryPerformanceCounter(&finished);
        if (FAILED(result) || !command) {
            fwprintf(stderr, L"Surrogate activation failed: 0x%08X\n", static_cast<unsigned int>(result));
            CoUninitialize();
            return 11;
        }
        wchar_t* title = nullptr;
        const HRESULT titleResult = command->GetTitle(nullptr, &title);
        const bool titleValid = SUCCEEDED(titleResult) && title && wcscmp(title, L"按颜色排序当前文件夹") == 0;
        CoTaskMemFree(title);
        const double activationMilliseconds = frequency.QuadPart > 0
            ? static_cast<double>(finished.QuadPart - started.QuadPart) * 1000.0 / static_cast<double>(frequency.QuadPart)
            : 0.0;
        double executeMilliseconds = 0.0;
        HRESULT executeResult = S_OK;
        if (activationAndExecute) {
            ComPtr<IExecuteCommand> executeCommand;
            executeResult = command.As(&executeCommand);
            if (SUCCEEDED(executeResult) && executeCommand) {
                executeResult = executeCommand->SetDirectory(L"D:\\DIY_windows");
            }
            if (SUCCEEDED(executeResult) && executeCommand) {
                QueryPerformanceCounter(&started);
                executeResult = executeCommand->Execute();
                QueryPerformanceCounter(&finished);
                executeMilliseconds = frequency.QuadPart > 0
                    ? static_cast<double>(finished.QuadPart - started.QuadPart) * 1000.0 / static_cast<double>(frequency.QuadPart)
                    : 0.0;
            }
        }
        command.Reset();
        CoUninitialize();
        if (!titleValid) {
            fwprintf(stderr, L"Surrogate title contract failed\n");
            return 12;
        }
        if (activationAndExecute) {
            if (FAILED(executeResult)) {
                fwprintf(stderr, L"Out-of-process Execute failed: 0x%08X, activation %.3f ms, execute %.3f ms\n",
                    static_cast<unsigned int>(executeResult), activationMilliseconds, executeMilliseconds);
                return 13;
            }
            wprintf(L"PASS: out-of-process activation %.3f ms, Execute %.3f ms\n",
                activationMilliseconds, executeMilliseconds);
        } else {
            wprintf(L"PASS: out-of-process COM activation, %.3f ms\n", activationMilliseconds);
        }
        return 0;
    }

    if (argumentCount != 2 || !arguments || !arguments[1]) {
        fwprintf(stderr, L"Usage: SortCommandTest.exe <dll-path> | --activate\n");
        return 2;
    }

    HMODULE module = LoadLibraryExW(
        arguments[1], nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!Check(module != nullptr, L"LoadLibraryExW")) return 3;

    auto getClassObject = reinterpret_cast<GetClassObject>(GetProcAddress(module, "DllGetClassObject"));
    auto canUnloadNow = reinterpret_cast<CanUnloadNow>(GetProcAddress(module, "DllCanUnloadNow"));
    bool passed = true;
    passed &= Check(getClassObject != nullptr, L"DllGetClassObject export");
    passed &= Check(canUnloadNow != nullptr, L"DllCanUnloadNow export");
    if (!passed) {
        FreeLibrary(module);
        return 4;
    }

    passed &= Check(canUnloadNow() == S_OK, L"initial unload state");
    passed &= Check(getClassObject(kBackgroundCommandClsid, IID_IClassFactory, nullptr) == E_POINTER, L"null class output");

    void* unknown = reinterpret_cast<void*>(1);
    HRESULT result = getClassObject(kUnknownClsid, IID_IClassFactory, &unknown);
    passed &= Check(result == CLASS_E_CLASSNOTAVAILABLE && unknown == nullptr, L"unknown class rejection");

    ComPtr<IClassFactory> factory;
    result = getClassObject(kBackgroundCommandClsid, IID_PPV_ARGS(factory.GetAddressOf()));
    passed &= Check(SUCCEEDED(result) && factory != nullptr, L"class factory creation");
    passed &= Check(canUnloadNow() == S_FALSE, L"factory pins DLL");
    if (!factory) {
        FreeLibrary(module);
        return 5;
    }

    passed &= Check(factory->CreateInstance(nullptr, IID_IExplorerCommand, nullptr) == E_POINTER, L"null instance output");
    void* aggregated = reinterpret_cast<void*>(1);
    result = factory->CreateInstance(reinterpret_cast<IUnknown*>(1), IID_IExplorerCommand, &aggregated);
    passed &= Check(result == CLASS_E_NOAGGREGATION && aggregated == nullptr, L"aggregation rejection");
    passed &= Check(factory->LockServer(FALSE) == E_UNEXPECTED, L"unbalanced unlock rejection");

    ComPtr<IExplorerCommand> command;
    result = factory->CreateInstance(nullptr, IID_PPV_ARGS(command.GetAddressOf()));
    passed &= Check(SUCCEEDED(result) && command != nullptr, L"command creation");
    if (command) {
        passed &= Check(command->QueryInterface(IID_IUnknown, nullptr) == E_POINTER, L"null QueryInterface output");
        wchar_t* icon = nullptr;
        result = command->GetIcon(nullptr, &icon);
        passed &= Check(SUCCEEDED(result) && icon && GetFileAttributesW(icon) != INVALID_FILE_ATTRIBUTES, L"icon path");
        CoTaskMemFree(icon);
        passed &= Check(command->GetIcon(nullptr, nullptr) == E_POINTER, L"null icon output");
        wchar_t* tip = reinterpret_cast<wchar_t*>(1);
        result = command->GetToolTip(nullptr, &tip);
        passed &= Check(result == E_NOTIMPL && tip == nullptr, L"tooltip contract");
        passed &= Check(command->GetToolTip(nullptr, nullptr) == E_POINTER, L"null tooltip output");
        passed &= Check(command->GetCanonicalName(nullptr) == E_POINTER, L"null canonical name output");
        passed &= Check(command->EnumSubCommands(nullptr) == E_POINTER, L"null subcommand output");
        IEnumExplorerCommand* children = reinterpret_cast<IEnumExplorerCommand*>(1);
        result = command->EnumSubCommands(&children);
        passed &= Check(result == E_NOTIMPL && children == nullptr, L"subcommand contract");

        ComPtr<IObjectWithSite> withSite;
        result = command.As(&withSite);
        passed &= Check(SUCCEEDED(result) && withSite != nullptr, L"IObjectWithSite support");
        if (withSite) {
            passed &= Check(withSite->SetSite(nullptr) == S_OK, L"clear site");
            passed &= Check(withSite->GetSite(IID_IUnknown, nullptr) == E_POINTER, L"null site output");
            void* site = reinterpret_cast<void*>(1);
            result = withSite->GetSite(IID_IUnknown, &site);
            passed &= Check(result == E_FAIL && site == nullptr, L"empty site contract");
        }

        ComPtr<IExecuteCommand> executeCommand;
        result = command.As(&executeCommand);
        passed &= Check(SUCCEEDED(result) && executeCommand != nullptr, L"IExecuteCommand support");
        if (executeCommand) {
            passed &= Check(executeCommand->SetKeyState(0) == S_OK, L"key state contract");
            passed &= Check(executeCommand->SetParameters(nullptr) == S_OK, L"null parameters contract");
            passed &= Check(executeCommand->SetDirectory(nullptr) == S_OK, L"null directory contract");
            passed &= Check(executeCommand->SetNoShowUI(TRUE) == S_OK, L"no-show-UI contract");
        }
    }
    command.Reset();

    std::atomic<unsigned int> failures{0};
    std::vector<std::thread> workers;
    constexpr unsigned int workerCount = 4;
    constexpr unsigned int iterations = 2000;
    workers.reserve(workerCount);
    for (unsigned int worker = 0; worker < workerCount; ++worker) {
        workers.emplace_back([&] {
            for (unsigned int iteration = 0; iteration < iterations; ++iteration) {
                if (!ExerciseOne(factory.Get())) failures.fetch_add(1, std::memory_order_relaxed);
            }
        });
    }
    for (auto& worker : workers) worker.join();
    passed &= Check(failures.load(std::memory_order_acquire) == 0, L"concurrent null/refcount stress");

    factory.Reset();
    passed &= Check(canUnloadNow() == S_OK, L"final unload state");
    FreeLibrary(module);

    if (passed) {
        wprintf(L"PASS: null checks, COM lifetime, and %u concurrent object exercises\n", workerCount * iterations);
        return 0;
    }
    return 1;
}
