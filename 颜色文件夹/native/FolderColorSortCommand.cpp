#define UNICODE
#define _UNICODE
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX

#include <windows.h>
#include <objbase.h>
#include <oaidl.h>
#include <exdisp.h>
#include <ocidl.h>
#include <servprov.h>
#include <shlobj.h>
#include <shlguid.h>
#include <shobjidl.h>
#include <wrl/client.h>

#include <atomic>
#include <cstdint>
#include <cstring>
#include <cwchar>
#include <exception>
#include <iterator>
#include <new>
#include <utility>

#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "uuid.lib")
#pragma comment(lib, "user32.lib")

using Microsoft::WRL::ComPtr;

namespace {

// These GUIDs are private to DIYWindows FolderColor and must remain stable.
constexpr GUID kBackgroundCommandClsid{
    0x5d83b866, 0x674b, 0x49f8, {0xa2, 0xbd, 0xd6, 0x2e, 0x5c, 0xb0, 0x63, 0x16}};
constexpr GUID kSiblingCommandClsid{
    0xe1466f0c, 0x337f, 0x4f0b, {0x8e, 0xc3, 0xec, 0x4d, 0xc4, 0xa2, 0xd6, 0x08}};

constexpr PROPERTYKEY kKeywordsProperty{
    {0xF29F85E0, 0x4FF9, 0x1068, {0xAB, 0x91, 0x08, 0x00, 0x2B, 0x27, 0xB3, 0xD9}}, 5};
constexpr PROPERTYKEY kItemNameDisplayProperty{
    {0xB725F130, 0x47EF, 0x101A, {0xA5, 0xF1, 0x02, 0x60, 0x8C, 0x9E, 0xEB, 0xAC}}, 10};
constexpr PROPERTYKEY kNoGroupProperty{{0}, 0};

HMODULE g_module = nullptr;
std::atomic<long> g_objectCount{0};
std::atomic<long> g_serverLocks{0};

enum class CommandKind {
    Background,
    Siblings,
};

bool SameGuid(REFGUID left, REFGUID right) noexcept {
    return InlineIsEqualGUID(left, right) != FALSE;
}

template <typename Callback>
HRESULT ComBoundary(Callback&& callback) noexcept {
    try {
        return callback();
    } catch (const std::bad_alloc&) {
        return E_OUTOFMEMORY;
    } catch (const std::exception&) {
        return E_UNEXPECTED;
    } catch (...) {
        return E_UNEXPECTED;
    }
}

HRESULT CopyForCom(const wchar_t* source, wchar_t** destination) noexcept {
    if (!destination) return E_POINTER;
    *destination = nullptr;
    if (!source) return E_INVALIDARG;

    const std::size_t length = wcsnlen_s(source, 32768);
    if (length >= 32768 || length > (SIZE_MAX / sizeof(wchar_t)) - 1) return HRESULT_FROM_WIN32(ERROR_BUFFER_OVERFLOW);
    const std::size_t bytes = (length + 1) * sizeof(wchar_t);
    auto* copy = static_cast<wchar_t*>(CoTaskMemAlloc(bytes));
    if (!copy) return E_OUTOFMEMORY;
    memcpy(copy, source, bytes);
    *destination = copy;
    return S_OK;
}

HRESULT CommandIconPath(wchar_t** destination) noexcept {
    if (!destination) return E_POINTER;
    *destination = nullptr;
    if (!g_module) return E_UNEXPECTED;

    wchar_t path[32768]{};
    const DWORD length = GetModuleFileNameW(g_module, path, static_cast<DWORD>(std::size(path)));
    if (!length || length >= std::size(path)) return HRESULT_FROM_WIN32(GetLastError());
    wchar_t* separator = wcsrchr(path, L'\\');
    if (!separator) return HRESULT_FROM_WIN32(ERROR_BAD_PATHNAME);
    *(separator + 1) = L'\0';
    constexpr wchar_t suffix[] = L"icons\\blue.ico";
    const std::size_t prefixLength = wcslen(path);
    if (prefixLength + std::size(suffix) > std::size(path)) return HRESULT_FROM_WIN32(ERROR_BUFFER_OVERFLOW);
    memcpy(path + prefixLength, suffix, sizeof(suffix));
    return CopyForCom(path, destination);
}

HRESULT TargetFolderView(const wchar_t* expectedDirectory, ComPtr<IFolderView2>& folderView) noexcept {
    folderView.Reset();
    const bool matchDirectory = expectedDirectory && *expectedDirectory;
    const HWND foreground = matchDirectory ? nullptr : GetAncestor(GetForegroundWindow(), GA_ROOT);
    if (!matchDirectory && !foreground) return HRESULT_FROM_WIN32(ERROR_INVALID_WINDOW_HANDLE);

    ComPtr<IShellWindows> windows;
    HRESULT result = CoCreateInstance(
        CLSID_ShellWindows, nullptr, CLSCTX_LOCAL_SERVER, IID_PPV_ARGS(windows.GetAddressOf()));
    if (FAILED(result)) return result;

    long count = 0;
    result = windows->get_Count(&count);
    if (FAILED(result)) return result;
    if (count < 0 || count > 4096) return HRESULT_FROM_WIN32(ERROR_INVALID_DATA);

    for (long index = 0; index < count; ++index) {
        VARIANT itemIndex{};
        itemIndex.vt = VT_I4;
        itemIndex.lVal = index;

        ComPtr<IDispatch> dispatch;
        if (FAILED(windows->Item(itemIndex, dispatch.GetAddressOf())) || !dispatch) continue;

        ComPtr<IWebBrowserApp> browserApp;
        if (FAILED(dispatch.As(&browserApp)) || !browserApp) continue;

        SHANDLE_PTR rawWindow = 0;
        if (FAILED(browserApp->get_HWND(&rawWindow)) || !rawWindow) continue;
        const HWND browserWindow = reinterpret_cast<HWND>(rawWindow);
        if (!matchDirectory && GetAncestor(browserWindow, GA_ROOT) != foreground) continue;

        ComPtr<IServiceProvider> serviceProvider;
        if (FAILED(browserApp.As(&serviceProvider)) || !serviceProvider) {
            if (matchDirectory) continue;
            return E_NOINTERFACE;
        }

        ComPtr<IShellBrowser> shellBrowser;
        result = serviceProvider->QueryService(
            SID_STopLevelBrowser, IID_PPV_ARGS(shellBrowser.GetAddressOf()));
        if (FAILED(result) || !shellBrowser) {
            if (matchDirectory) continue;
            return FAILED(result) ? result : E_NOINTERFACE;
        }

        ComPtr<IShellView> shellView;
        result = shellBrowser->QueryActiveShellView(shellView.GetAddressOf());
        if (FAILED(result) || !shellView) {
            if (matchDirectory) continue;
            return FAILED(result) ? result : E_NOINTERFACE;
        }

        result = shellView.As(&folderView);
        if (FAILED(result) || !folderView) {
            if (matchDirectory) continue;
            return FAILED(result) ? result : E_NOINTERFACE;
        }
        if (matchDirectory) {
            ComPtr<IPersistFolder2> persistFolder;
            result = folderView->GetFolder(
                IID_IPersistFolder2, reinterpret_cast<void**>(persistFolder.GetAddressOf()));
            if (FAILED(result) || !persistFolder) {
                folderView.Reset();
                continue;
            }
            PIDLIST_ABSOLUTE currentItem = nullptr;
            result = persistFolder->GetCurFolder(&currentItem);
            if (FAILED(result) || !currentItem) {
                folderView.Reset();
                continue;
            }
            wchar_t currentPath[32768]{};
            const BOOL converted = SHGetPathFromIDListEx(
                currentItem, currentPath, static_cast<DWORD>(std::size(currentPath)), GPFIDL_DEFAULT);
            CoTaskMemFree(currentItem);
            if (!converted || _wcsicmp(currentPath, expectedDirectory) != 0) {
                folderView.Reset();
                continue;
            }
        }
        return S_OK;
    }
    return HRESULT_FROM_WIN32(ERROR_NOT_FOUND);
}

HRESULT SortFolderView(const wchar_t* expectedDirectory) noexcept {
    ComPtr<IFolderView2> folderView;
    HRESULT result = TargetFolderView(expectedDirectory, folderView);
    if (FAILED(result)) return result;

    // Grouping failure is non-fatal; sorting itself remains valid inside an existing group.
    folderView->SetGroupBy(kNoGroupProperty, FALSE);
    const SORTCOLUMN columns[] = {
        {kKeywordsProperty, SORT_DESCENDING},
        {kItemNameDisplayProperty, SORT_ASCENDING},
    };
    result = folderView->SetSortColumns(columns, static_cast<int>(std::size(columns)));
    if (FAILED(result)) return result;

    SORTCOLUMN applied{};
    result = folderView->GetSortColumns(&applied, 1);
    if (FAILED(result)) return result;
    if (!IsEqualPropertyKey(applied.propkey, kKeywordsProperty) || applied.direction != SORT_DESCENDING) {
        return HRESULT_FROM_WIN32(ERROR_INVALID_STATE);
    }
    return S_OK;
}

class ExplorerCommand final : public IExplorerCommand, public IExecuteCommand, public IObjectWithSite {
public:
    explicit ExplorerCommand(CommandKind kind) noexcept : kind_(kind) {
        g_objectCount.fetch_add(1, std::memory_order_relaxed);
    }

    ExplorerCommand(const ExplorerCommand&) = delete;
    ExplorerCommand& operator=(const ExplorerCommand&) = delete;

    IFACEMETHODIMP QueryInterface(REFIID interfaceId, void** object) noexcept override {
        if (!object) return E_POINTER;
        *object = nullptr;
        if (SameGuid(interfaceId, IID_IUnknown) || SameGuid(interfaceId, IID_IExplorerCommand)) {
            *object = static_cast<IExplorerCommand*>(this);
        } else if (SameGuid(interfaceId, IID_IExecuteCommand)) {
            *object = static_cast<IExecuteCommand*>(this);
        } else if (SameGuid(interfaceId, IID_IObjectWithSite)) {
            *object = static_cast<IObjectWithSite*>(this);
        } else {
            return E_NOINTERFACE;
        }
        AddRef();
        return S_OK;
    }

    IFACEMETHODIMP_(ULONG) AddRef() noexcept override {
        return references_.fetch_add(1, std::memory_order_relaxed) + 1;
    }

    IFACEMETHODIMP_(ULONG) Release() noexcept override {
        const ULONG previous = references_.fetch_sub(1, std::memory_order_acq_rel);
        if (previous == 1) {
            delete this;
            return 0;
        }
        return previous - 1;
    }

    IFACEMETHODIMP GetTitle(IShellItemArray*, wchar_t** title) noexcept override {
        return CopyForCom(
            kind_ == CommandKind::Background ? L"按颜色排序当前文件夹" : L"按颜色排序同级文件夹",
            title);
    }

    IFACEMETHODIMP GetIcon(IShellItemArray*, wchar_t** icon) noexcept override {
        return CommandIconPath(icon);
    }

    IFACEMETHODIMP GetToolTip(IShellItemArray*, wchar_t** toolTip) noexcept override {
        if (!toolTip) return E_POINTER;
        *toolTip = nullptr;
        return E_NOTIMPL;
    }

    IFACEMETHODIMP GetCanonicalName(GUID* commandName) noexcept override {
        if (!commandName) return E_POINTER;
        *commandName = kind_ == CommandKind::Background ? kBackgroundCommandClsid : kSiblingCommandClsid;
        return S_OK;
    }

    IFACEMETHODIMP GetState(IShellItemArray*, BOOL, EXPCMDSTATE* state) noexcept override {
        if (!state) return E_POINTER;
        *state = ECS_ENABLED;
        return S_OK;
    }

    IFACEMETHODIMP Invoke(IShellItemArray*, IBindCtx*) noexcept override {
        return ComBoundary([] { return SortFolderView(nullptr); });
    }

    IFACEMETHODIMP GetFlags(EXPCMDFLAGS* flags) noexcept override {
        if (!flags) return E_POINTER;
        *flags = ECF_DEFAULT;
        return S_OK;
    }

    IFACEMETHODIMP EnumSubCommands(IEnumExplorerCommand** commands) noexcept override {
        if (!commands) return E_POINTER;
        *commands = nullptr;
        return E_NOTIMPL;
    }

    IFACEMETHODIMP SetKeyState(DWORD) noexcept override { return S_OK; }
    IFACEMETHODIMP SetParameters(const wchar_t*) noexcept override { return S_OK; }
    IFACEMETHODIMP SetPosition(POINT) noexcept override { return S_OK; }
    IFACEMETHODIMP SetShowWindow(int) noexcept override { return S_OK; }
    IFACEMETHODIMP SetNoShowUI(BOOL) noexcept override { return S_OK; }
    IFACEMETHODIMP SetDirectory(const wchar_t* directory) noexcept override {
        directory_[0] = L'\0';
        if (!directory || !*directory) return S_OK;
        const std::size_t length = wcsnlen_s(directory, std::size(directory_));
        if (length >= std::size(directory_)) return HRESULT_FROM_WIN32(ERROR_BUFFER_OVERFLOW);
        memcpy(directory_, directory, (length + 1) * sizeof(wchar_t));
        while (length > 3 && (directory_[wcslen(directory_) - 1] == L'\\' || directory_[wcslen(directory_) - 1] == L'/')) {
            directory_[wcslen(directory_) - 1] = L'\0';
        }
        return S_OK;
    }
    IFACEMETHODIMP Execute() noexcept override {
        return ComBoundary([this] { return SortFolderView(directory_[0] ? directory_ : nullptr); });
    }

    IFACEMETHODIMP SetSite(IUnknown* site) noexcept override {
        return ComBoundary([&] {
            site_ = site;
            return S_OK;
        });
    }

    IFACEMETHODIMP GetSite(REFIID interfaceId, void** site) noexcept override {
        if (!site) return E_POINTER;
        *site = nullptr;
        if (!site_) return E_FAIL;
        return site_->QueryInterface(interfaceId, site);
    }

private:
    ~ExplorerCommand() noexcept {
        site_.Reset();
        g_objectCount.fetch_sub(1, std::memory_order_relaxed);
    }

    std::atomic<ULONG> references_{1};
    const CommandKind kind_;
    ComPtr<IUnknown> site_;
    wchar_t directory_[32768]{};
};

class CommandClassFactory final : public IClassFactory {
public:
    explicit CommandClassFactory(CommandKind kind) noexcept : kind_(kind) {
        g_objectCount.fetch_add(1, std::memory_order_relaxed);
    }

    CommandClassFactory(const CommandClassFactory&) = delete;
    CommandClassFactory& operator=(const CommandClassFactory&) = delete;

    IFACEMETHODIMP QueryInterface(REFIID interfaceId, void** object) noexcept override {
        if (!object) return E_POINTER;
        *object = nullptr;
        if (!SameGuid(interfaceId, IID_IUnknown) && !SameGuid(interfaceId, IID_IClassFactory)) {
            return E_NOINTERFACE;
        }
        *object = static_cast<IClassFactory*>(this);
        AddRef();
        return S_OK;
    }

    IFACEMETHODIMP_(ULONG) AddRef() noexcept override {
        return references_.fetch_add(1, std::memory_order_relaxed) + 1;
    }

    IFACEMETHODIMP_(ULONG) Release() noexcept override {
        const ULONG previous = references_.fetch_sub(1, std::memory_order_acq_rel);
        if (previous == 1) {
            delete this;
            return 0;
        }
        return previous - 1;
    }

    IFACEMETHODIMP CreateInstance(IUnknown* outer, REFIID interfaceId, void** object) noexcept override {
        if (!object) return E_POINTER;
        *object = nullptr;
        if (outer) return CLASS_E_NOAGGREGATION;
        return ComBoundary([&] {
            auto* command = new (std::nothrow) ExplorerCommand(kind_);
            if (!command) return E_OUTOFMEMORY;
            const HRESULT result = command->QueryInterface(interfaceId, object);
            command->Release();
            return result;
        });
    }

    IFACEMETHODIMP LockServer(BOOL lock) noexcept override {
        if (lock) {
            g_serverLocks.fetch_add(1, std::memory_order_relaxed);
        } else {
            const long previous = g_serverLocks.fetch_sub(1, std::memory_order_acq_rel);
            if (previous <= 0) {
                g_serverLocks.store(0, std::memory_order_release);
                return E_UNEXPECTED;
            }
        }
        return S_OK;
    }

private:
    ~CommandClassFactory() noexcept {
        g_objectCount.fetch_sub(1, std::memory_order_relaxed);
    }

    std::atomic<ULONG> references_{1};
    const CommandKind kind_;
};

} // namespace

extern "C" HRESULT __stdcall DllGetClassObject(REFCLSID classId, REFIID interfaceId, void** object) {
    if (!object) return E_POINTER;
    *object = nullptr;

    CommandKind kind{};
    if (SameGuid(classId, kBackgroundCommandClsid)) {
        kind = CommandKind::Background;
    } else if (SameGuid(classId, kSiblingCommandClsid)) {
        kind = CommandKind::Siblings;
    } else {
        return CLASS_E_CLASSNOTAVAILABLE;
    }

    return ComBoundary([&] {
        auto* factory = new (std::nothrow) CommandClassFactory(kind);
        if (!factory) return E_OUTOFMEMORY;
        const HRESULT result = factory->QueryInterface(interfaceId, object);
        factory->Release();
        return result;
    });
}

extern "C" HRESULT __stdcall DllCanUnloadNow() {
    return g_objectCount.load(std::memory_order_acquire) == 0 &&
                   g_serverLocks.load(std::memory_order_acquire) == 0
               ? S_OK
               : S_FALSE;
}

BOOL WINAPI DllMain(HINSTANCE instance, DWORD reason, void*) noexcept {
    if (reason == DLL_PROCESS_ATTACH) {
        wchar_t hostPath[32768]{};
        const DWORD hostLength = GetModuleFileNameW(nullptr, hostPath, static_cast<DWORD>(std::size(hostPath)));
        if (!hostLength || hostLength >= std::size(hostPath)) return FALSE;
        const wchar_t* hostName = wcsrchr(hostPath, L'\\');
        hostName = hostName ? hostName + 1 : hostPath;
        if (_wcsicmp(hostName, L"explorer.exe") == 0) return FALSE;
        g_module = instance;
        DisableThreadLibraryCalls(instance);
    }
    return TRUE;
}
