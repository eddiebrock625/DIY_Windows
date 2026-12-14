#define UNICODE
#define _UNICODE
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX

#include <windows.h>
#include <knownfolders.h>
#include <objbase.h>
#include <shellapi.h>
#include <shlobj.h>
#include <shlwapi.h>

#include <algorithm>
#include <array>
#include <cerrno>
#include <cstdint>
#include <cstring>
#include <cwchar>
#include <cwctype>
#include <filesystem>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <system_error>
#include <utility>
#include <vector>

#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "shlwapi.lib")
#pragma comment(lib, "uuid.lib")
#pragma comment(lib, "user32.lib")

namespace {

constexpr wchar_t kMarkerSection[] = L"DIYWindows.FolderColor";
constexpr wchar_t kOwner[] = L"DIYWindows.FolderColor";
constexpr wchar_t kSummaryPropertySection[] = L"{F29F85E0-4FF9-1068-AB91-08002B27B3D9}";
constexpr wchar_t kColorPropertySection[] = L"{D67BD909-8602-4948-9B6D-D5F8FF395DEE}";
constexpr wchar_t kProductVersion[] = L"1.0.0";
constexpr wchar_t kMetadataFormatVersion[] = L"5";
constexpr wchar_t kDefaultPreset[] = L"classic";
constexpr wchar_t kDefaultColorOrder[] = L"red,orange,yellow,green,blue,purple,gray";
// desktop.ini is normally only a few KiB. A bounded input keeps the short-lived
// command host below a predictable memory ceiling even for hostile folders.
constexpr std::uint64_t kMaxSourceDesktopIniBytes = 4ull * 1024ull * 1024ull;
// UTF-16 conversion can at most double the 4 MiB source; one extra MiB leaves
// room for Shell and product metadata while retaining a strict upper bound.
constexpr std::uint64_t kMaxManagedDesktopIniBytes = 9ull * 1024ull * 1024ull;

struct ColorInfo {
    const wchar_t* key;
    const wchar_t* label;
    const wchar_t* sortToken;
};

constexpr std::array<ColorInfo, 7> kColors{{
    {L"red", L"红色", L"~DIY-FolderColor-07-Red"},
    {L"orange", L"橙色", L"~DIY-FolderColor-06-Orange"},
    {L"yellow", L"黄色", L"~DIY-FolderColor-05-Yellow"},
    {L"green", L"绿色", L"~DIY-FolderColor-04-Green"},
    {L"blue", L"蓝色", L"~DIY-FolderColor-03-Blue"},
    {L"purple", L"紫色", L"~DIY-FolderColor-02-Purple"},
    {L"gray", L"灰色", L"~DIY-FolderColor-01-Gray"},
}};

class AppError final : public std::exception {
public:
    explicit AppError(std::wstring message) : message_(std::move(message)) {}
    const wchar_t* wide_message() const noexcept { return message_.c_str(); }

private:
    std::wstring message_;
};

[[noreturn]] void Fail(std::wstring message) {
    throw AppError(std::move(message));
}

std::wstring Win32Message(DWORD error) {
    wchar_t* buffer = nullptr;
    const DWORD length = FormatMessageW(
        FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS,
        nullptr,
        error,
        0,
        reinterpret_cast<wchar_t*>(&buffer),
        0,
        nullptr);
    std::wstring result = length && buffer ? std::wstring(buffer, length) : L"未知错误";
    if (buffer) {
        LocalFree(buffer);
    }
    while (!result.empty() && (result.back() == L'\r' || result.back() == L'\n' || result.back() == L' ')) {
        result.pop_back();
    }
    return result;
}

[[noreturn]] void FailWin32(const std::wstring& context, DWORD error = GetLastError()) {
    Fail(context + L"（" + Win32Message(error) + L"，错误码 " + std::to_wstring(error) + L"）");
}

std::wstring HResultText(HRESULT hr) {
    wchar_t value[16]{};
    swprintf_s(value, L"0x%08X", static_cast<unsigned int>(hr));
    return value;
}

std::wstring ToLower(std::wstring value) {
    if (!value.empty()) {
        CharLowerBuffW(value.data(), static_cast<DWORD>(value.size()));
    }
    return value;
}

bool EqualsInsensitive(std::wstring_view left, std::wstring_view right) {
    if (left.size() != right.size()) {
        return false;
    }
    return CompareStringOrdinal(
               left.data(), static_cast<int>(left.size()),
               right.data(), static_cast<int>(right.size()), TRUE) == CSTR_EQUAL;
}

std::filesystem::path ExecutablePath() {
    std::wstring buffer(32768, L'\0');
    const DWORD length = GetModuleFileNameW(nullptr, buffer.data(), static_cast<DWORD>(buffer.size()));
    if (!length || length >= buffer.size()) {
        FailWin32(L"无法获取程序路径");
    }
    buffer.resize(length);
    return std::filesystem::path(buffer);
}

DWORD AttributesOf(const std::filesystem::path& path) {
    const DWORD attributes = GetFileAttributesW(path.c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES) {
        FailWin32(L"无法读取属性：" + path.wstring());
    }
    return attributes;
}

void SetAttributes(const std::filesystem::path& path, DWORD attributes) {
    if (!SetFileAttributesW(path.c_str(), attributes)) {
        FailWin32(L"无法设置属性：" + path.wstring());
    }
}

bool PathExists(const std::filesystem::path& path) {
    return GetFileAttributesW(path.c_str()) != INVALID_FILE_ATTRIBUTES;
}

std::filesystem::path NormalizeFolderPath(const std::wstring& input) {
    if (input.empty()) {
        Fail(L"文件夹路径为空。");
    }

    const DWORD required = GetFullPathNameW(input.c_str(), 0, nullptr, nullptr);
    if (!required) {
        FailWin32(L"无法解析文件夹路径");
    }
    std::wstring full(required, L'\0');
    const DWORD length = GetFullPathNameW(input.c_str(), required, full.data(), nullptr);
    if (!length || length >= required) {
        FailWin32(L"无法规范化文件夹路径");
    }
    full.resize(length);

    while (full.size() > 3 && (full.back() == L'\\' || full.back() == L'/')) {
        full.pop_back();
    }
    if (full.size() >= MAX_PATH) {
        Fail(L"Windows 原生文件夹定制接口只支持少于 260 个字符的路径。");
    }
    if (PathIsRootW(full.c_str())) {
        Fail(L"为安全起见，不允许修改磁盘根目录。");
    }

    const DWORD attributes = GetFileAttributesW(full.c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES) {
        FailWin32(L"文件夹不存在或无法访问：" + full);
    }
    if (!(attributes & FILE_ATTRIBUTE_DIRECTORY)) {
        Fail(L"目标不是文件夹：" + full);
    }
    if (attributes & FILE_ATTRIBUTE_REPARSE_POINT) {
        Fail(L"为防止意外修改链接目标，不支持符号链接、目录联接或其他重解析点：" + full);
    }
    return std::filesystem::path(full);
}

std::filesystem::path ParentFolder(const std::filesystem::path& path) {
    const auto parent = path.parent_path();
    if (parent.empty()) {
        Fail(L"无法确定父目录：" + path.wstring());
    }
    return parent;
}

std::uint64_t FolderHash(std::wstring value) {
    value = ToLower(std::move(value));
    std::uint64_t hash = 1469598103934665603ull;
    for (wchar_t ch : value) {
        hash ^= static_cast<std::uint16_t>(ch);
        hash *= 1099511628211ull;
    }
    return hash;
}

class FolderMutex {
public:
    explicit FolderMutex(const std::filesystem::path& folder) {
        wchar_t name[96]{};
        swprintf_s(name, L"Local\\DIYWindows.FolderColor.%016llX", FolderHash(folder.wstring()));
        handle_ = CreateMutexW(nullptr, FALSE, name);
        if (!handle_) {
            FailWin32(L"无法创建文件夹操作锁");
        }
        const DWORD wait = WaitForSingleObject(handle_, 10000);
        if (wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED) {
            const DWORD waitError = wait == WAIT_FAILED ? GetLastError() : ERROR_SUCCESS;
            CloseHandle(handle_);
            handle_ = nullptr;
            if (wait == WAIT_TIMEOUT) {
                Fail(L"另一个颜色操作正在处理此文件夹，请稍后重试。");
            }
            FailWin32(L"无法获取文件夹操作锁", waitError);
        }
        locked_ = true;
    }

    FolderMutex(const FolderMutex&) = delete;
    FolderMutex& operator=(const FolderMutex&) = delete;

    ~FolderMutex() {
        if (locked_) {
            ReleaseMutex(handle_);
        }
        if (handle_) {
            CloseHandle(handle_);
        }
    }

private:
    HANDLE handle_ = nullptr;
    bool locked_ = false;
};

std::filesystem::path LocalAppDataPath() {
    PWSTR raw = nullptr;
    const HRESULT result = SHGetKnownFolderPath(FOLDERID_LocalAppData, KF_FLAG_DEFAULT, nullptr, &raw);
    if (FAILED(result) || !raw) {
        Fail(L"无法获取 LocalAppData 路径。HRESULT=" + HResultText(result));
    }
    std::filesystem::path path(raw);
    CoTaskMemFree(raw);
    return path;
}

std::filesystem::path BackupRoot() {
    const auto root = LocalAppDataPath() / L"DIYWindows" / L"FolderColor" / L"backups";
    std::error_code error;
    std::filesystem::create_directories(root, error);
    if (error) {
        Fail(L"无法创建备份目录：" + root.wstring() + L"（错误码 " + std::to_wstring(error.value()) + L"）");
    }
    return root;
}

std::vector<std::uint8_t> ReadAllBytes(
    const std::filesystem::path& path,
    std::uint64_t maximumBytes = kMaxSourceDesktopIniBytes) {
    HANDLE file = CreateFileW(
        path.c_str(), GENERIC_READ,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        FailWin32(L"无法读取文件：" + path.wstring());
    }

    LARGE_INTEGER size{};
    if (!GetFileSizeEx(file, &size)) {
        const DWORD error = GetLastError();
        CloseHandle(file);
        FailWin32(L"无法读取文件大小：" + path.wstring(), error);
    }
    if (size.QuadPart < 0 || static_cast<std::uint64_t>(size.QuadPart) > maximumBytes) {
        CloseHandle(file);
        const auto maximumMiB = maximumBytes / (1024ull * 1024ull);
        Fail(L"desktop.ini 超过 " + std::to_wstring(maximumMiB) + L" MiB 安全上限，未作修改：" + path.wstring());
    }

    std::vector<std::uint8_t> bytes(static_cast<std::size_t>(size.QuadPart));
    std::size_t offset = 0;
    while (offset < bytes.size()) {
        const DWORD chunk = static_cast<DWORD>(std::min<std::size_t>(bytes.size() - offset, 1u << 20));
        DWORD read = 0;
        if (!ReadFile(file, bytes.data() + offset, chunk, &read, nullptr)) {
            const DWORD error = GetLastError();
            CloseHandle(file);
            FailWin32(L"读取文件失败：" + path.wstring(), error);
        }
        if (!read) {
            CloseHandle(file);
            Fail(L"文件读取提前结束：" + path.wstring());
        }
        offset += read;
    }
    CloseHandle(file);
    return bytes;
}

void WriteAllBytes(const std::filesystem::path& path, const std::vector<std::uint8_t>& bytes, DWORD creationDisposition) {
    HANDLE file = CreateFileW(
        path.c_str(), GENERIC_WRITE, 0, nullptr, creationDisposition,
        FILE_ATTRIBUTE_NORMAL | FILE_FLAG_WRITE_THROUGH, nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        FailWin32(L"无法写入文件：" + path.wstring());
    }

    std::size_t offset = 0;
    while (offset < bytes.size()) {
        const DWORD chunk = static_cast<DWORD>(std::min<std::size_t>(bytes.size() - offset, 1u << 20));
        DWORD written = 0;
        if (!WriteFile(file, bytes.data() + offset, chunk, &written, nullptr) || written != chunk) {
            const DWORD error = GetLastError();
            CloseHandle(file);
            FailWin32(L"写入文件失败：" + path.wstring(), error);
        }
        offset += written;
    }
    if (!FlushFileBuffers(file)) {
        const DWORD error = GetLastError();
        CloseHandle(file);
        FailWin32(L"刷新文件数据失败：" + path.wstring(), error);
    }
    CloseHandle(file);
}

std::wstring DecodeText(const std::vector<std::uint8_t>& bytes) {
    if (bytes.size() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE) {
        if ((bytes.size() - 2) % sizeof(wchar_t) != 0) {
            Fail(L"UTF-16 desktop.ini 的字节长度无效。");
        }
        const std::size_t characters = (bytes.size() - 2) / sizeof(wchar_t);
        std::wstring result(characters, L'\0');
        if (characters) {
            memcpy(result.data(), bytes.data() + 2, characters * sizeof(wchar_t));
        }
        return result;
    }

    UINT codePage = CP_ACP;
    DWORD flags = 0;
    std::size_t offset = 0;
    if (bytes.size() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF) {
        codePage = CP_UTF8;
        flags = MB_ERR_INVALID_CHARS;
        offset = 3;
    }
    if (offset == bytes.size()) {
        return {};
    }
    const int inputLength = static_cast<int>(bytes.size() - offset);
    const int needed = MultiByteToWideChar(codePage, flags, reinterpret_cast<const char*>(bytes.data() + offset), inputLength, nullptr, 0);
    if (!needed) {
        FailWin32(L"desktop.ini 文本编码无效");
    }
    std::wstring result(needed, L'\0');
    if (!MultiByteToWideChar(codePage, flags, reinterpret_cast<const char*>(bytes.data() + offset), inputLength, result.data(), needed)) {
        FailWin32(L"无法解码 desktop.ini");
    }
    return result;
}

std::vector<std::uint8_t> EncodeUtf16(std::wstring_view text) {
    std::vector<std::uint8_t> bytes(2 + text.size() * sizeof(wchar_t));
    bytes[0] = 0xFF;
    bytes[1] = 0xFE;
    if (!text.empty()) {
        memcpy(bytes.data() + 2, text.data(), text.size() * sizeof(wchar_t));
    }
    return bytes;
}

std::wstring ReadIni(
    const std::filesystem::path& path,
    const wchar_t* section,
    const wchar_t* key,
    const wchar_t* fallback = L"") {
    std::array<wchar_t, 32768> buffer{};
    GetPrivateProfileStringW(section, key, fallback, buffer.data(), static_cast<DWORD>(buffer.size()), path.c_str());
    return buffer.data();
}

void WriteIni(const std::filesystem::path& path, const wchar_t* section, const wchar_t* key, const std::wstring& value) {
    if (!WritePrivateProfileStringW(section, key, value.c_str(), path.c_str())) {
        FailWin32(L"无法写入 desktop.ini 键：" + std::wstring(key));
    }
}

void DeleteIniKey(const std::filesystem::path& path, const wchar_t* section, const wchar_t* key) {
    if (!WritePrivateProfileStringW(section, key, nullptr, path.c_str())) {
        const DWORD error = GetLastError();
        if (error != ERROR_SUCCESS) {
            FailWin32(L"无法清理旧图标配置：" + std::wstring(key), error);
        }
    }
}

void FlushIniCache(const std::filesystem::path& path) {
    WritePrivateProfileStringW(nullptr, nullptr, nullptr, path.c_str());
}

void FlushFileOnDisk(const std::filesystem::path& path) {
    HANDLE file = CreateFileW(
        path.c_str(), GENERIC_WRITE, FILE_SHARE_READ,
        nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        FailWin32(L"无法打开文件以刷新数据：" + path.wstring());
    }
    if (!FlushFileBuffers(file)) {
        const DWORD error = GetLastError();
        CloseHandle(file);
        FailWin32(L"无法刷新文件数据：" + path.wstring(), error);
    }
    CloseHandle(file);
}

std::wstring NewGuid() {
    GUID guid{};
    const HRESULT result = CoCreateGuid(&guid);
    if (FAILED(result)) {
        Fail(L"无法生成备份编号。HRESULT=" + HResultText(result));
    }
    wchar_t text[39]{};
    if (StringFromGUID2(guid, text, static_cast<int>(std::size(text))) != 39) {
        Fail(L"无法格式化备份编号。");
    }
    return text;
}

bool IsValidGuidText(const std::wstring& text) {
    if (text.size() != 38 || text.front() != L'{' || text.back() != L'}') {
        return false;
    }
    constexpr std::array<std::size_t, 4> hyphens{{9, 14, 19, 24}};
    for (std::size_t index = 1; index + 1 < text.size(); ++index) {
        if (std::find(hyphens.begin(), hyphens.end(), index) != hyphens.end()) {
            if (text[index] != L'-') {
                return false;
            }
        } else if (!iswxdigit(text[index])) {
            return false;
        }
    }
    GUID guid{};
    return SUCCEEDED(CLSIDFromString(text.c_str(), &guid));
}

std::wstring AttributeLetters(DWORD attributes) {
    std::wstring result;
    if (attributes & FILE_ATTRIBUTE_READONLY) result += L'R';
    if (attributes & FILE_ATTRIBUTE_ARCHIVE) result += L'A';
    if (attributes & FILE_ATTRIBUTE_SYSTEM) result += L'S';
    if (attributes & FILE_ATTRIBUTE_HIDDEN) result += L'H';
    return result;
}

DWORD LegacyAttributesFromLetters(std::wstring_view letters) {
    DWORD result = FILE_ATTRIBUTE_NORMAL;
    auto enable = [&](wchar_t value, DWORD attribute) {
        if (letters.find(value) != std::wstring_view::npos) {
            if (result == FILE_ATTRIBUTE_NORMAL) result = 0;
            result |= attribute;
        }
    };
    enable(L'R', FILE_ATTRIBUTE_READONLY);
    enable(L'A', FILE_ATTRIBUTE_ARCHIVE);
    enable(L'S', FILE_ATTRIBUTE_SYSTEM);
    enable(L'H', FILE_ATTRIBUTE_HIDDEN);
    return result;
}

std::optional<DWORD> ParseDword(const std::wstring& value) {
    if (value.empty()) return std::nullopt;
    wchar_t* end = nullptr;
    errno = 0;
    const unsigned long parsed = wcstoul(value.c_str(), &end, 10);
    if (errno != 0 || !end || *end != L'\0' || parsed > 0xFFFFFFFFul) {
        return std::nullopt;
    }
    return static_cast<DWORD>(parsed);
}

void RestoreFolderBits(const std::filesystem::path& folder, bool hadSystem, bool hadReadOnly) {
    DWORD attributes = AttributesOf(folder);
    if (hadSystem) attributes |= FILE_ATTRIBUTE_SYSTEM;
    else attributes &= ~FILE_ATTRIBUTE_SYSTEM;
    if (hadReadOnly) attributes |= FILE_ATTRIBUTE_READONLY;
    else attributes &= ~FILE_ATTRIBUTE_READONLY;
    if (attributes == 0) attributes = FILE_ATTRIBUTE_NORMAL;
    SetAttributes(folder, attributes);
}

void SetNativeFolderIcon(const std::filesystem::path& folder, const std::filesystem::path& icon) {
    SHFOLDERCUSTOMSETTINGS settings{};
    settings.dwSize = sizeof(settings);
    settings.dwMask = FCSM_ICONFILE;
    std::wstring iconText = icon.wstring();
    settings.pszIconFile = iconText.data();
    settings.cchIconFile = 0;
    settings.iIconIndex = 0;
    const HRESULT result = SHGetSetFolderCustomSettings(&settings, folder.c_str(), FCS_FORCEWRITE);
    if (FAILED(result)) {
        Fail(L"Windows Shell 写入文件夹图标失败。HRESULT=" + HResultText(result));
    }
}

void NotifyShell(const std::filesystem::path& folder) {
    PIDLIST_ABSOLUTE item = nullptr;
    if (SUCCEEDED(SHParseDisplayName(folder.c_str(), nullptr, &item, 0, nullptr)) && item) {
        SHChangeNotify(SHCNE_ATTRIBUTES | SHCNE_UPDATEITEM, SHCNF_IDLIST | SHCNF_FLUSH, item, nullptr);
        CoTaskMemFree(item);
    } else {
        SHChangeNotify(SHCNE_ATTRIBUTES | SHCNE_UPDATEITEM, SHCNF_PATHW | SHCNF_FLUSH, folder.c_str(), nullptr);
    }

    const auto parent = folder.parent_path();
    PIDLIST_ABSOLUTE parentItem = nullptr;
    if (!parent.empty() && SUCCEEDED(SHParseDisplayName(parent.c_str(), nullptr, &parentItem, 0, nullptr)) && parentItem) {
        SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_IDLIST | SHCNF_FLUSH, parentItem, nullptr);
        CoTaskMemFree(parentItem);
    } else if (!parent.empty()) {
        SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW | SHCNF_FLUSH, parent.c_str(), nullptr);
    }
}

const ColorInfo* FindColor(std::wstring_view key) {
    for (const auto& color : kColors) {
        if (EqualsInsensitive(key, color.key)) {
            return &color;
        }
    }
    return nullptr;
}

std::filesystem::path SettingsFile() {
    std::wstring overridePath(32768, L'\0');
    const DWORD overrideLength = GetEnvironmentVariableW(
        L"FOLDERCOLOR_SETTINGS_PATH", overridePath.data(), static_cast<DWORD>(overridePath.size()));
    if (overrideLength > 0 && overrideLength < overridePath.size()) {
        overridePath.resize(overrideLength);
        std::filesystem::path path(overridePath);
        if (!path.is_absolute() || path.filename().empty()) Fail(L"测试设置路径必须是绝对文件路径。");
        std::error_code error;
        std::filesystem::create_directories(path.parent_path(), error);
        if (error) Fail(L"无法创建测试设置目录：" + path.parent_path().wstring());
        return path;
    }
    const auto root = LocalAppDataPath() / L"DIYWindows" / L"FolderColor";
    std::error_code error;
    std::filesystem::create_directories(root, error);
    if (error) {
        Fail(L"无法创建设置目录：" + root.wstring() + L"（错误码 " + std::to_wstring(error.value()) + L"）");
    }
    return root / L"settings.ini";
}

bool IsSafeIdentifier(std::wstring_view value) {
    if (value.empty() || value.size() > 32) return false;
    for (const wchar_t character : value) {
        if (!((character >= L'a' && character <= L'z') ||
              (character >= L'0' && character <= L'9') || character == L'-')) {
            return false;
        }
    }
    return true;
}

std::wstring Trim(std::wstring value) {
    const auto first = value.find_first_not_of(L" \t\r\n");
    if (first == std::wstring::npos) return {};
    const auto last = value.find_last_not_of(L" \t\r\n");
    return value.substr(first, last - first + 1);
}

std::vector<std::wstring> ParseColorList(std::wstring_view csv, bool requireEveryColor) {
    std::vector<std::wstring> result;
    std::size_t start = 0;
    while (start <= csv.size()) {
        const std::size_t comma = csv.find(L',', start);
        std::wstring value = Trim(std::wstring(csv.substr(
            start, comma == std::wstring_view::npos ? csv.size() - start : comma - start)));
        value = ToLower(std::move(value));
        if (value.empty() || !FindColor(value)) {
            Fail(L"颜色列表包含无效值：" + value);
        }
        for (const auto& existing : result) {
            if (EqualsInsensitive(existing, value)) Fail(L"颜色列表包含重复值：" + value);
        }
        result.push_back(std::move(value));
        if (comma == std::wstring_view::npos) break;
        start = comma + 1;
    }
    if (result.empty() || (requireEveryColor && result.size() != kColors.size())) {
        Fail(requireEveryColor ? L"排序列表必须且只能包含全部 7 个颜色。" : L"至少需要启用一个颜色。");
    }
    return result;
}

std::wstring JoinColorList(const std::vector<std::wstring>& colors) {
    std::wstring result;
    for (std::size_t index = 0; index < colors.size(); ++index) {
        if (index) result += L',';
        result += colors[index];
    }
    return result;
}

std::vector<std::wstring> ColorOrder() {
    const auto settings = SettingsFile();
    const std::wstring configured = ReadIni(settings, L"Sorting", L"ColorOrder", kDefaultColorOrder);
    try {
        return ParseColorList(configured, true);
    } catch (const AppError&) {
        return ParseColorList(kDefaultColorOrder, true);
    }
}

std::vector<std::wstring> EnabledColors() {
    const auto settings = SettingsFile();
    const std::wstring configured = ReadIni(settings, L"Palette", L"EnabledColors", kDefaultColorOrder);
    try {
        return ParseColorList(configured, false);
    } catch (const AppError&) {
        return ParseColorList(kDefaultColorOrder, false);
    }
}

bool IsColorEnabled(std::wstring_view key) {
    for (const auto& enabled : EnabledColors()) {
        if (EqualsInsensitive(enabled, key)) return true;
    }
    return false;
}

unsigned ColorSortRank(std::wstring_view key) {
    const auto order = ColorOrder();
    for (std::size_t index = 0; index < order.size(); ++index) {
        if (EqualsInsensitive(order[index], key)) {
            return static_cast<unsigned>(order.size() - index);
        }
    }
    Fail(L"排序设置缺少颜色：" + std::wstring(key));
}

std::wstring ActivePreset() {
    std::wstring preset = ToLower(Trim(ReadIni(SettingsFile(), L"Palette", L"ActivePreset", kDefaultPreset)));
    return IsSafeIdentifier(preset) ? preset : std::wstring(kDefaultPreset);
}

bool FeatureEnabled(const wchar_t* key, bool fallback = true) {
    return ReadIni(SettingsFile(), L"Features", key, fallback ? L"1" : L"0") == L"1";
}

std::filesystem::path CurrentIconPath(const ColorInfo& color) {
    const auto root = ExecutablePath().parent_path() / L"icons";
    const auto current = root / L"current" / (std::wstring(color.key) + L".ico");
    if (PathExists(current)) return current;
    return root / (std::wstring(color.key) + L".ico");
}

void WriteSetting(const wchar_t* section, const wchar_t* key, const std::wstring& value) {
    const auto path = SettingsFile();
    FolderMutex lock(path.parent_path());
    if (PathExists(path)) {
        const DWORD attributes = AttributesOf(path);
        if ((attributes & FILE_ATTRIBUTE_DIRECTORY) || (attributes & FILE_ATTRIBUTE_REPARSE_POINT)) {
            Fail(L"设置文件不能是目录或重解析点：" + path.wstring());
        }
    }

    const auto temporary = path.parent_path() /
        (path.filename().wstring() + L".new-" + NewGuid());
    try {
        if (PathExists(path)) {
            if (!CopyFileW(path.c_str(), temporary.c_str(), TRUE)) {
                FailWin32(L"无法暂存设置文件。");
            }
        } else {
            WriteAllBytes(temporary, EncodeUtf16(L""), CREATE_NEW);
        }
        WriteIni(temporary, section, key, value);
        FlushIniCache(temporary);
        FlushFileOnDisk(temporary);
        if (ReadIni(temporary, section, key) != value) {
            Fail(L"设置写入后校验失败：" + std::wstring(key));
        }
        if (!MoveFileExW(temporary.c_str(), path.c_str(),
                         MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
            FailWin32(L"无法原子替换设置文件。");
        }
    } catch (...) {
        if (PathExists(temporary)) DeleteFileW(temporary.c_str());
        throw;
    }
}

std::wstring FeatureKey(std::wstring name) {
    name = ToLower(Trim(std::move(name)));
    if (name == L"master") return L"MasterEnabled";
    if (name == L"contextmenu") return L"ContextMenuEnabled";
    if (name == L"explorermetadata") return L"ExplorerMetadataEnabled";
    if (name == L"syncmenu") return L"SyncMenuEnabled";
    Fail(L"未知功能开关：" + name);
}

std::optional<std::wstring> OriginalKeywordsValue(const std::filesystem::path& originalIni) {
    if (originalIni.empty()) return std::nullopt;
    const std::wstring original = ReadIni(originalIni, kSummaryPropertySection, L"Prop5");
    if (original.empty()) return std::nullopt;
    const std::size_t comma = original.find(L',');
    if (comma == std::wstring::npos) {
        Fail(L"原有文件夹标签格式无法安全保留，未作修改：" + originalIni.wstring());
    }
    const std::wstring variant = original.substr(0, comma);
    if (variant != L"31" && variant != L"4127") {
        Fail(L"原有文件夹标签类型无法安全保留，未作修改：" + originalIni.wstring());
    }
    return original;
}

std::wstring BuildColorPropertyValue(const ColorInfo& color) {
    // VT_LPWSTR followed by the stable token. The registered property schema maps
    // this token to a localized color label for both native sorting and grouping.
    return L"31," + std::wstring(color.sortToken);
}

void ClearWritableDesktopIniAttributes(const std::filesystem::path& ini) {
    DWORD attributes = AttributesOf(ini);
    attributes &= ~(FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM);
    if (attributes == 0) attributes = FILE_ATTRIBUTE_NORMAL;
    SetAttributes(ini, attributes);
}

void DeleteDesktopIniIfPresent(const std::filesystem::path& ini) {
    const DWORD attributes = GetFileAttributesW(ini.c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES) return;
    ClearWritableDesktopIniAttributes(ini);
    if (!DeleteFileW(ini.c_str())) {
        FailWin32(L"无法删除 desktop.ini：" + ini.wstring());
    }
}

void ApplyColor(const std::wstring& colorKey, const std::filesystem::path& folder) {
    if (!FeatureEnabled(L"MasterEnabled")) {
        Fail(L"文件夹颜色功能已在设置中关闭。恢复原样仍然可用。");
    }
    const ColorInfo* color = FindColor(colorKey);
    if (!color) {
        Fail(L"不支持的颜色：" + colorKey);
    }
    if (!IsColorEnabled(color->key)) {
        Fail(L"这个颜色已在设置中关闭：" + std::wstring(color->label));
    }

    FolderMutex lock(folder);
    const auto icon = CurrentIconPath(*color);
    const DWORD iconAttributes = AttributesOf(icon);
    if (iconAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)) {
        Fail(L"图标资源类型不安全：" + icon.wstring());
    }

    const auto backupRoot = BackupRoot();
    const auto ini = folder / L"desktop.ini";
    const bool iniExisted = PathExists(ini);
    const bool managed = iniExisted && ReadIni(ini, kMarkerSection, L"Managed", L"0") == L"1";
    const DWORD folderAttributesBefore = AttributesOf(folder);
    const DWORD iniAttributesBefore = iniExisted ? AttributesOf(ini) : FILE_ATTRIBUTE_NORMAL;
    const std::vector<std::uint8_t> iniBytesBefore = iniExisted
        ? ReadAllBytes(ini, managed ? kMaxManagedDesktopIniBytes : kMaxSourceDesktopIniBytes)
        : std::vector<std::uint8_t>{};
    std::wstring backupId;
    bool originalIniExists = false;
    DWORD originalIniAttributes = FILE_ATTRIBUTE_NORMAL;
    bool originalFolderHadSystem = false;
    bool originalFolderHadReadOnly = false;
    bool permanentBackupCreated = false;
    std::filesystem::path permanentBackup;

    if (managed) {
        backupId = ReadIni(ini, kMarkerSection, L"BackupId");
        if (!IsValidGuidText(backupId)) {
            Fail(L"desktop.ini 中的备份编号无效，已停止操作。");
        }
        originalIniExists = ReadIni(ini, kMarkerSection, L"OriginalIniExists", L"0") == L"1";
        const auto numericAttributes = ParseDword(ReadIni(ini, kMarkerSection, L"OriginalIniAttributesValue"));
        originalIniAttributes = numericAttributes.value_or(
            LegacyAttributesFromLetters(ReadIni(ini, kMarkerSection, L"OriginalIniAttributes")));
        originalFolderHadSystem = ReadIni(ini, kMarkerSection, L"OriginalFolderHadSystem", L"0") == L"1";
        originalFolderHadReadOnly = ReadIni(ini, kMarkerSection, L"OriginalFolderHadReadOnly", L"0") == L"1";
        permanentBackup = backupRoot / (backupId + L".desktop.ini");
        if (originalIniExists && !PathExists(permanentBackup)) {
            Fail(L"原始 desktop.ini 备份缺失，已停止操作：" + permanentBackup.wstring());
        }
    } else {
        backupId = NewGuid();
        originalIniExists = iniExisted;
        originalIniAttributes = iniAttributesBefore;
        originalFolderHadSystem = (folderAttributesBefore & FILE_ATTRIBUTE_SYSTEM) != 0;
        originalFolderHadReadOnly = (folderAttributesBefore & FILE_ATTRIBUTE_READONLY) != 0;
        permanentBackup = backupRoot / (backupId + L".desktop.ini");
        if (originalIniExists) {
            WriteAllBytes(permanentBackup, iniBytesBefore, CREATE_NEW);
            if (ReadAllBytes(permanentBackup) != iniBytesBefore) {
                DeleteFileW(permanentBackup.c_str());
                Fail(L"原始 desktop.ini 备份校验失败，已停止操作。");
            }
            permanentBackupCreated = true;
        }
    }

    const std::filesystem::path originalIniForKeywords = originalIniExists ? permanentBackup : std::filesystem::path{};

    try {
        const auto originalKeywords = OriginalKeywordsValue(originalIniForKeywords);
        if (iniExisted) {
            ClearWritableDesktopIniAttributes(ini);
            WriteAllBytes(ini, EncodeUtf16(DecodeText(iniBytesBefore)), CREATE_ALWAYS);
        } else {
            WriteAllBytes(ini, EncodeUtf16(L""), CREATE_NEW);
        }

        DeleteIniKey(ini, L".ShellClassInfo", L"IconResource");
        DeleteIniKey(ini, L".ShellClassInfo", L"IconFile");
        DeleteIniKey(ini, L".ShellClassInfo", L"IconIndex");
        FlushIniCache(ini);

        SetNativeFolderIcon(folder, icon);
        if (!PathExists(ini)) {
            Fail(L"Windows Shell 未生成 desktop.ini。");
        }
        std::wstring iconEntry = ReadIni(ini, L".ShellClassInfo", L"IconResource");
        if (iconEntry.empty()) {
            iconEntry = ReadIni(ini, L".ShellClassInfo", L"IconFile");
        }
        if (iconEntry.empty() || !EqualsInsensitive(iconEntry.substr(0, icon.wstring().size()), icon.wstring())) {
            Fail(L"Windows Shell 写入后的图标路径校验失败。");
        }
        RestoreFolderBits(folder, originalFolderHadSystem, true);

        ClearWritableDesktopIniAttributes(ini);
        WriteIni(ini, kMarkerSection, L"Managed", L"1");
        WriteIni(ini, kMarkerSection, L"FormatVersion", kMetadataFormatVersion);
        WriteIni(ini, kMarkerSection, L"Engine", L"Native");
        WriteIni(ini, kMarkerSection, L"BackupId", backupId);
        WriteIni(ini, kMarkerSection, L"OriginalIniExists", originalIniExists ? L"1" : L"0");
        WriteIni(ini, kMarkerSection, L"OriginalIniAttributes", AttributeLetters(originalIniAttributes));
        WriteIni(ini, kMarkerSection, L"OriginalIniAttributesValue", std::to_wstring(originalIniAttributes));
        WriteIni(ini, kMarkerSection, L"OriginalFolderHadSystem", originalFolderHadSystem ? L"1" : L"0");
        WriteIni(ini, kMarkerSection, L"OriginalFolderHadReadOnly", originalFolderHadReadOnly ? L"1" : L"0");
        WriteIni(ini, kMarkerSection, L"Color", color->key);
        WriteIni(ini, kMarkerSection, L"Preset", ActivePreset());
        if (originalKeywords) {
            WriteIni(ini, kSummaryPropertySection, L"Prop5", *originalKeywords);
        } else {
            DeleteIniKey(ini, kSummaryPropertySection, L"Prop5");
        }
        if (FeatureEnabled(L"ExplorerMetadataEnabled")) {
            WriteIni(ini, kColorPropertySection, L"Prop2", BuildColorPropertyValue(*color));
            WriteIni(ini, kColorPropertySection, L"Prop3", L"19," + std::to_wstring(ColorSortRank(color->key)));
        } else {
            DeleteIniKey(ini, kColorPropertySection, L"Prop2");
            DeleteIniKey(ini, kColorPropertySection, L"Prop3");
        }
        FlushIniCache(ini);
        FlushFileOnDisk(ini);

        DWORD iniAttributes = AttributesOf(ini);
        iniAttributes |= FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
        iniAttributes &= ~FILE_ATTRIBUTE_READONLY;
        SetAttributes(ini, iniAttributes);
        NotifyShell(folder);
    } catch (...) {
        try {
            DeleteDesktopIniIfPresent(ini);
            if (iniExisted) {
                WriteAllBytes(ini, iniBytesBefore, CREATE_NEW);
                SetAttributes(ini, iniAttributesBefore);
            }
            RestoreFolderBits(
                folder,
                (folderAttributesBefore & FILE_ATTRIBUTE_SYSTEM) != 0,
                (folderAttributesBefore & FILE_ATTRIBUTE_READONLY) != 0);
            if (permanentBackupCreated) {
                DeleteFileW(permanentBackup.c_str());
            }
            NotifyShell(folder);
        } catch (...) {
            // 保留原始异常；备份仍位于 LocalAppData，可用于人工恢复。
        }
        throw;
    }
}

void RestoreFolder(const std::filesystem::path& folder) {
    FolderMutex lock(folder);
    const auto ini = folder / L"desktop.ini";
    if (!PathExists(ini)) {
        Fail(L"这个文件夹没有由本工具管理的颜色。");
    }
    if (ReadIni(ini, kMarkerSection, L"Managed", L"0") != L"1") {
        Fail(L"这个 desktop.ini 不属于本工具，未作修改。");
    }

    const std::wstring backupId = ReadIni(ini, kMarkerSection, L"BackupId");
    if (!IsValidGuidText(backupId)) {
        Fail(L"desktop.ini 中的备份编号无效，已停止恢复。");
    }
    const bool originalIniExists = ReadIni(ini, kMarkerSection, L"OriginalIniExists", L"0") == L"1";
    const auto numericAttributes = ParseDword(ReadIni(ini, kMarkerSection, L"OriginalIniAttributesValue"));
    const DWORD originalIniAttributes = numericAttributes.value_or(
        LegacyAttributesFromLetters(ReadIni(ini, kMarkerSection, L"OriginalIniAttributes")));
    const bool originalFolderHadSystem = ReadIni(ini, kMarkerSection, L"OriginalFolderHadSystem", L"0") == L"1";
    const bool originalFolderHadReadOnly = ReadIni(ini, kMarkerSection, L"OriginalFolderHadReadOnly", L"0") == L"1";
    const auto permanentBackup = BackupRoot() / (backupId + L".desktop.ini");
    if (originalIniExists && !PathExists(permanentBackup)) {
        Fail(L"原始 desktop.ini 备份缺失，已停止恢复：" + permanentBackup.wstring());
    }

    const DWORD folderAttributesBefore = AttributesOf(folder);
    const DWORD iniAttributesBefore = AttributesOf(ini);
    const auto iniBytesBefore = ReadAllBytes(ini, kMaxManagedDesktopIniBytes);
    const auto originalBytes = originalIniExists ? ReadAllBytes(permanentBackup) : std::vector<std::uint8_t>{};

    try {
        DeleteDesktopIniIfPresent(ini);
        if (originalIniExists) {
            WriteAllBytes(ini, originalBytes, CREATE_NEW);
            SetAttributes(ini, originalIniAttributes);
        }
        RestoreFolderBits(folder, originalFolderHadSystem, originalFolderHadReadOnly);
        NotifyShell(folder);
        if (PathExists(permanentBackup)) {
            DeleteFileW(permanentBackup.c_str());
        }
    } catch (...) {
        try {
            DeleteDesktopIniIfPresent(ini);
            WriteAllBytes(ini, iniBytesBefore, CREATE_NEW);
            SetAttributes(ini, iniAttributesBefore);
            RestoreFolderBits(
                folder,
                (folderAttributesBefore & FILE_ATTRIBUTE_SYSTEM) != 0,
                (folderAttributesBefore & FILE_ATTRIBUTE_READONLY) != 0);
            NotifyShell(folder);
        } catch (...) {
            // 保留原始异常；当前配置和永久备份尽可能保持不变。
        }
        throw;
    }
}

bool EnsureSortMetadata(const std::filesystem::path& folder) {
    FolderMutex lock(folder);
    const auto ini = folder / L"desktop.ini";
    if (!PathExists(ini) || ReadIni(ini, kMarkerSection, L"Managed", L"0") != L"1") {
        return false;
    }

    const std::wstring colorKey = ToLower(ReadIni(ini, kMarkerSection, L"Color"));
    const ColorInfo* color = FindColor(colorKey);
    if (!color) {
        Fail(L"检测到无效的颜色元数据，未继续同步：" + folder.wstring());
    }

    const std::wstring backupId = ReadIni(ini, kMarkerSection, L"BackupId");
    if (!IsValidGuidText(backupId)) {
        Fail(L"desktop.ini 中的备份编号无效，未继续同步：" + folder.wstring());
    }
    const bool originalIniExists = ReadIni(ini, kMarkerSection, L"OriginalIniExists", L"0") == L"1";
    const auto permanentBackup = BackupRoot() / (backupId + L".desktop.ini");
    if (originalIniExists && !PathExists(permanentBackup)) {
        Fail(L"原始 desktop.ini 备份缺失，未继续同步：" + permanentBackup.wstring());
    }

    const auto originalKeywords = OriginalKeywordsValue(
        originalIniExists ? permanentBackup : std::filesystem::path{});
    const bool metadataEnabled = FeatureEnabled(L"ExplorerMetadataEnabled");
    const std::wstring desiredColor = metadataEnabled ? BuildColorPropertyValue(*color) : L"";
    const std::wstring desiredRank = metadataEnabled
        ? L"19," + std::to_wstring(ColorSortRank(color->key)) : L"";
    const std::wstring currentKeywords = ReadIni(ini, kSummaryPropertySection, L"Prop5");
    const bool keywordsMatch = originalKeywords ? currentKeywords == *originalKeywords : currentKeywords.empty();
    if (keywordsMatch &&
        ReadIni(ini, kColorPropertySection, L"Prop2") == desiredColor &&
        ReadIni(ini, kColorPropertySection, L"Prop3") == desiredRank &&
        ReadIni(ini, kMarkerSection, L"FormatVersion") == kMetadataFormatVersion) {
        return false;
    }

    const DWORD attributesBefore = AttributesOf(ini);
    const auto bytesBefore = ReadAllBytes(ini, kMaxManagedDesktopIniBytes);
    try {
        ClearWritableDesktopIniAttributes(ini);
        if (originalKeywords) {
            WriteIni(ini, kSummaryPropertySection, L"Prop5", *originalKeywords);
        } else {
            DeleteIniKey(ini, kSummaryPropertySection, L"Prop5");
        }
        if (metadataEnabled) {
            WriteIni(ini, kColorPropertySection, L"Prop2", desiredColor);
            WriteIni(ini, kColorPropertySection, L"Prop3", desiredRank);
        } else {
            DeleteIniKey(ini, kColorPropertySection, L"Prop2");
            DeleteIniKey(ini, kColorPropertySection, L"Prop3");
        }
        WriteIni(ini, kMarkerSection, L"FormatVersion", kMetadataFormatVersion);
        FlushIniCache(ini);
        FlushFileOnDisk(ini);
        SetAttributes(ini, attributesBefore);
    } catch (...) {
        try {
            DeleteDesktopIniIfPresent(ini);
            WriteAllBytes(ini, bytesBefore, CREATE_NEW);
            SetAttributes(ini, attributesBefore);
        } catch (...) {
            // 保留原始异常；此文件夹的永久备份仍在 LocalAppData。
        }
        throw;
    }
    return true;
}

void MigrateExplorerColorProperties(const std::filesystem::path& folder) {
    bool metadataChanged = false;
    WIN32_FIND_DATAW data{};
    const auto pattern = folder / L"*";
    HANDLE find = FindFirstFileExW(
        pattern.c_str(), FindExInfoBasic, &data, FindExSearchNameMatch, nullptr, FIND_FIRST_EX_LARGE_FETCH);
    if (find == INVALID_HANDLE_VALUE && GetLastError() == ERROR_INVALID_PARAMETER) {
        find = FindFirstFileExW(pattern.c_str(), FindExInfoBasic, &data, FindExSearchNameMatch, nullptr, 0);
    }
    if (find == INVALID_HANDLE_VALUE) {
        FailWin32(L"无法枚举目录：" + folder.wstring());
    }

    do {
        if (!(data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) ||
            (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) ||
            wcscmp(data.cFileName, L".") == 0 || wcscmp(data.cFileName, L"..") == 0) {
            continue;
        }
        metadataChanged = EnsureSortMetadata(folder / data.cFileName) || metadataChanged;
    } while (FindNextFileW(find, &data));

    const DWORD findError = GetLastError();
    FindClose(find);
    if (findError != ERROR_NO_MORE_FILES) {
        FailWin32(L"枚举目录中断：" + folder.wstring(), findError);
    }
    if (metadataChanged) {
        NotifyShell(folder);
    }
}

bool StderrMode() {
    wchar_t value[8]{};
    if (GetEnvironmentVariableW(L"FOLDERCOLOR_ERROR_STDERR", value, static_cast<DWORD>(std::size(value))) > 0 && value[0] == L'1') {
        return true;
    }
    const HANDLE error = GetStdHandle(STD_ERROR_HANDLE);
    return error && error != INVALID_HANDLE_VALUE && GetFileType(error) != FILE_TYPE_UNKNOWN;
}

std::string Utf8(std::wstring_view text) {
    if (text.empty()) return {};
    const int needed = WideCharToMultiByte(CP_UTF8, 0, text.data(), static_cast<int>(text.size()), nullptr, 0, nullptr, nullptr);
    if (!needed) return {};
    std::string result(needed, '\0');
    WideCharToMultiByte(CP_UTF8, 0, text.data(), static_cast<int>(text.size()), result.data(), needed, nullptr, nullptr);
    return result;
}

void WriteStdout(std::wstring_view text) {
    const std::string utf8 = Utf8(text);
    HANDLE output = GetStdHandle(STD_OUTPUT_HANDLE);
    if (!output || output == INVALID_HANDLE_VALUE) return;
    std::size_t offset = 0;
    while (offset < utf8.size()) {
        const DWORD chunk = static_cast<DWORD>(std::min<std::size_t>(utf8.size() - offset, 1u << 20));
        DWORD written = 0;
        if (!WriteFile(output, utf8.data() + offset, chunk, &written, nullptr) || !written) return;
        offset += written;
    }
}

std::wstring JsonString(std::wstring_view value) {
    std::wstring result = L"\"";
    result.reserve(value.size() + 2);
    constexpr wchar_t hex[] = L"0123456789ABCDEF";
    for (const wchar_t character : value) {
        switch (character) {
        case L'\"': result += L"\\\""; break;
        case L'\\': result += L"\\\\"; break;
        case L'\b': result += L"\\b"; break;
        case L'\f': result += L"\\f"; break;
        case L'\n': result += L"\\n"; break;
        case L'\r': result += L"\\r"; break;
        case L'\t': result += L"\\t"; break;
        default:
            if (character < 0x20) {
                result += L"\\u00";
                result += hex[(character >> 4) & 0x0F];
                result += hex[character & 0x0F];
            } else {
                result += character;
            }
        }
    }
    result += L'\"';
    return result;
}

std::wstring JsonArray(const std::vector<std::wstring>& values) {
    std::wstring result = L"[";
    for (std::size_t index = 0; index < values.size(); ++index) {
        if (index) result += L',';
        result += JsonString(values[index]);
    }
    result += L']';
    return result;
}

std::filesystem::path PresetsRoot() {
    return ExecutablePath().parent_path() / L"icons" / L"presets";
}

bool PresetComplete(const std::filesystem::path& folder) {
    const DWORD folderAttributes = GetFileAttributesW(folder.c_str());
    if (folderAttributes == INVALID_FILE_ATTRIBUTES || !(folderAttributes & FILE_ATTRIBUTE_DIRECTORY) ||
        (folderAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) return false;
    for (const auto& color : kColors) {
        const auto icon = folder / (std::wstring(color.key) + L".ico");
        const DWORD attributes = GetFileAttributesW(icon.c_str());
        if (attributes == INVALID_FILE_ATTRIBUTES ||
            (attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT))) return false;
    }
    return true;
}

std::vector<std::wstring> InstalledPresets() {
    std::vector<std::wstring> result;
    const auto root = PresetsRoot();
    WIN32_FIND_DATAW data{};
    HANDLE find = FindFirstFileExW((root / L"*").c_str(), FindExInfoBasic, &data, FindExSearchNameMatch, nullptr, 0);
    if (find == INVALID_HANDLE_VALUE) return result;
    do {
        if (!(data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) ||
            (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) ||
            wcscmp(data.cFileName, L".") == 0 || wcscmp(data.cFileName, L"..") == 0) continue;
        std::wstring name = ToLower(data.cFileName);
        if (IsSafeIdentifier(name) && PresetComplete(root / name)) result.push_back(std::move(name));
    } while (FindNextFileW(find, &data));
    FindClose(find);
    std::sort(result.begin(), result.end());
    return result;
}

void SelectPreset(std::wstring preset) {
    preset = ToLower(Trim(std::move(preset)));
    if (!IsSafeIdentifier(preset)) Fail(L"颜色方案标识只能包含小写字母、数字和连字符。");
    const auto sourceRoot = PresetsRoot() / preset;
    if (!PresetComplete(sourceRoot)) Fail(L"颜色方案不存在或缺少 7 个 ICO：" + preset);

    const auto iconRoot = ExecutablePath().parent_path() / L"icons";
    const auto currentRoot = iconRoot / L"current";
    std::error_code directoryError;
    std::filesystem::create_directories(currentRoot, directoryError);
    if (directoryError) Fail(L"无法创建当前颜色方案目录：" + currentRoot.wstring());
    const DWORD currentAttributes = AttributesOf(currentRoot);
    if (currentAttributes & FILE_ATTRIBUTE_REPARSE_POINT) Fail(L"当前颜色方案目录不能是重解析点。");

    struct PendingIcon {
        std::filesystem::path destination;
        std::filesystem::path temporary;
        bool existed = false;
        DWORD attributes = FILE_ATTRIBUTE_NORMAL;
        std::vector<std::uint8_t> original;
    };
    std::vector<PendingIcon> pending;
    const std::wstring transaction = NewGuid();
    try {
        for (const auto& color : kColors) {
            const auto source = sourceRoot / (std::wstring(color.key) + L".ico");
            for (const auto& destination : std::array<std::filesystem::path, 2>{
                    currentRoot / (std::wstring(color.key) + L".ico"),
                    iconRoot / (std::wstring(color.key) + L".ico")}) {
                PendingIcon item;
                item.destination = destination;
                item.temporary = destination.wstring() + L".new-" + transaction;
                item.existed = PathExists(destination);
                if (item.existed) {
                    item.attributes = AttributesOf(destination);
                    item.original = ReadAllBytes(destination);
                }
                if (!CopyFileW(source.c_str(), item.temporary.c_str(), TRUE)) {
                    FailWin32(L"无法暂存颜色方案图标：" + source.wstring());
                }
                if (ReadAllBytes(item.temporary) != ReadAllBytes(source)) {
                    Fail(L"颜色方案图标复制校验失败：" + source.wstring());
                }
                pending.push_back(std::move(item));
            }
        }
        for (auto& item : pending) {
            if (!MoveFileExW(item.temporary.c_str(), item.destination.c_str(),
                             MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
                FailWin32(L"无法切换颜色方案图标：" + item.destination.wstring());
            }
        }
        WriteSetting(L"Palette", L"ActivePreset", preset);
    } catch (...) {
        for (auto& item : pending) {
            if (PathExists(item.temporary)) DeleteFileW(item.temporary.c_str());
            if (item.existed) {
                try {
                    WriteAllBytes(item.destination, item.original, CREATE_ALWAYS);
                    SetAttributes(item.destination, item.attributes);
                } catch (...) {
                }
            } else if (PathExists(item.destination)) {
                DeleteFileW(item.destination.c_str());
            }
        }
        throw;
    }
    SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST | SHCNF_FLUSH, nullptr, nullptr);
}

void PrintSettings() {
    const auto order = ColorOrder();
    const auto enabled = EnabledColors();
    const auto presets = InstalledPresets();
    WriteStdout(
        L"{\"schemaVersion\":1,\"activePreset\":" + JsonString(ActivePreset()) +
        L",\"availablePresets\":" + JsonArray(presets) +
        L",\"colorOrder\":" + JsonArray(order) +
        L",\"enabledColors\":" + JsonArray(enabled) +
        L",\"features\":{\"master\":" + (FeatureEnabled(L"MasterEnabled") ? L"true" : L"false") +
        L",\"contextMenu\":" + (FeatureEnabled(L"ContextMenuEnabled") ? L"true" : L"false") +
        L",\"explorerMetadata\":" + (FeatureEnabled(L"ExplorerMetadataEnabled") ? L"true" : L"false") +
        L",\"syncMenu\":" + (FeatureEnabled(L"SyncMenuEnabled") ? L"true" : L"false") + L"}}\r\n");
}

void SetFeature(const std::wstring& name, const std::wstring& value) {
    if (value != L"0" && value != L"1") Fail(L"开关值必须是 0 或 1。");
    const std::wstring key = FeatureKey(name);
    WriteSetting(L"Features", key.c_str(), value);
    PrintSettings();
}

void SetColorOrder(const std::wstring& value) {
    const auto parsed = ParseColorList(value, true);
    WriteSetting(L"Sorting", L"ColorOrder", JoinColorList(parsed));
    PrintSettings();
}

void SetEnabledColors(const std::wstring& value) {
    const auto parsed = ParseColorList(value, false);
    WriteSetting(L"Palette", L"EnabledColors", JoinColorList(parsed));
    PrintSettings();
}

std::wstring ArchitectureName() {
#if defined(_M_ARM64)
    return L"arm64";
#elif defined(_M_X64)
    return L"x64";
#else
    return L"unsupported";
#endif
}

std::wstring WindowsVersion() {
    OSVERSIONINFOW version{};
    version.dwOSVersionInfoSize = sizeof(version);
    using RtlGetVersionFunction = LONG(WINAPI*)(OSVERSIONINFOW*);
    HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
    auto rtlGetVersion = ntdll
        ? reinterpret_cast<RtlGetVersionFunction>(GetProcAddress(ntdll, "RtlGetVersion"))
        : nullptr;
    if (!rtlGetVersion || rtlGetVersion(&version) != 0) return L"unknown";
    return std::to_wstring(version.dwMajorVersion) + L"." +
        std::to_wstring(version.dwMinorVersion) + L"." + std::to_wstring(version.dwBuildNumber);
}

void PrintVersion() {
    WriteStdout(L"{\"product\":\"DIYWindows.FolderColor\",\"version\":" +
        JsonString(kProductVersion) + L",\"architecture\":" + JsonString(ArchitectureName()) + L"}\r\n");
}

void InspectFolder(const std::filesystem::path& folder) {
    const auto ini = folder / L"desktop.ini";
    const bool iniExists = PathExists(ini);
    const bool managed = iniExists && ReadIni(ini, kMarkerSection, L"Managed", L"0") == L"1";
    const std::wstring color = managed ? ToLower(ReadIni(ini, kMarkerSection, L"Color")) : L"";
    const std::wstring formatVersion = managed ? ReadIni(ini, kMarkerSection, L"FormatVersion") : L"";
    const std::wstring backupId = managed ? ReadIni(ini, kMarkerSection, L"BackupId") : L"";
    const bool backupIdValid = managed && IsValidGuidText(backupId);
    const bool originalIniExists = managed && ReadIni(ini, kMarkerSection, L"OriginalIniExists", L"0") == L"1";
    const bool backupPresent = backupIdValid && PathExists(BackupRoot() / (backupId + L".desktop.ini"));
    const bool healthy = !managed || (FindColor(color) && backupIdValid && (!originalIniExists || backupPresent));

    WriteStdout(
        L"{\"path\":" + JsonString(folder.wstring()) +
        L",\"managed\":" + (managed ? L"true" : L"false") +
        L",\"healthy\":" + (healthy ? L"true" : L"false") +
        L",\"color\":" + (color.empty() ? L"null" : JsonString(color)) +
        L",\"formatVersion\":" + (formatVersion.empty() ? L"null" : JsonString(formatVersion)) +
        L",\"originalIniExists\":" + (originalIniExists ? L"true" : L"false") +
        L",\"backupPresent\":" + (backupPresent ? L"true" : L"false") + L"}\r\n");
}

void RunDoctor() {
    bool iconsHealthy = true;
    const auto iconRoot = ExecutablePath().parent_path() / L"icons";
    for (const auto& color : kColors) {
        const auto icon = iconRoot / (std::wstring(color.key) + L".ico");
        const DWORD attributes = GetFileAttributesW(icon.c_str());
        if (attributes == INVALID_FILE_ATTRIBUTES || (attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT))) {
            iconsHealthy = false;
        }
    }

    bool backupWritable = false;
    const auto probe = BackupRoot() / (NewGuid() + L".doctor.tmp");
    HANDLE file = CreateFileW(probe.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_NEW,
                              FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, nullptr);
    if (file != INVALID_HANDLE_VALUE) {
        backupWritable = true;
        CloseHandle(file);
    }

    const bool supportedArchitecture = ArchitectureName() != L"unsupported";
    const bool healthy = iconsHealthy && backupWritable && supportedArchitecture;
    WriteStdout(
        L"{\"product\":\"DIYWindows.FolderColor\",\"version\":" + JsonString(kProductVersion) +
        L",\"architecture\":" + JsonString(ArchitectureName()) +
        L",\"windowsVersion\":" + JsonString(WindowsVersion()) +
        L",\"iconsHealthy\":" + (iconsHealthy ? L"true" : L"false") +
        L",\"backupWritable\":" + (backupWritable ? L"true" : L"false") +
        L",\"healthy\":" + (healthy ? L"true" : L"false") + L"}\r\n");
    if (!healthy) Fail(L"环境诊断未通过，请检查图标资源、备份目录权限和程序架构。");
}

std::wstring FromSystemEncoding(const char* text) {
    if (!text || !*text) return {};
    const int length = static_cast<int>(strlen(text));
    const int needed = MultiByteToWideChar(CP_ACP, 0, text, length, nullptr, 0);
    if (!needed) return L"无法转换异常文本";
    std::wstring result(needed, L'\0');
    if (!MultiByteToWideChar(CP_ACP, 0, text, length, result.data(), needed)) {
        return L"无法转换异常文本";
    }
    return result;
}

void ReportError(const std::wstring& message) {
    const std::wstring full = L"文件夹颜色操作失败。\r\n\r\n" + message;
    if (StderrMode()) {
        const std::string utf8 = Utf8(full + L"\r\n");
        HANDLE error = GetStdHandle(STD_ERROR_HANDLE);
        if (error && error != INVALID_HANDLE_VALUE) {
            DWORD written = 0;
            WriteFile(error, utf8.data(), static_cast<DWORD>(utf8.size()), &written, nullptr);
        }
    } else {
        MessageBoxW(nullptr, full.c_str(), L"文件夹颜色", MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
    }
}

void EnableBestDpiAwareness() {
    using SetDpiContext = BOOL(WINAPI*)(DPI_AWARENESS_CONTEXT);
    if (HMODULE user32 = GetModuleHandleW(L"user32.dll")) {
        if (auto setContext = reinterpret_cast<SetDpiContext>(GetProcAddress(user32, "SetProcessDpiAwarenessContext"))) {
            setContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }
}

} // namespace

int WINAPI wWinMain(HINSTANCE, HINSTANCE, PWSTR, int) {
    EnableBestDpiAwareness();
    const HRESULT comResult = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    const bool uninitializeCom = SUCCEEDED(comResult);
    int exitCode = 0;

    try {
        int argumentCount = 0;
        std::unique_ptr<wchar_t*, decltype(&LocalFree)> arguments(
            CommandLineToArgvW(GetCommandLineW(), &argumentCount), &LocalFree);
        if (!arguments || argumentCount < 2) {
            Fail(L"缺少操作参数。可用操作：version、doctor、inspect、apply、restore、migrate-children、migrate-parent、settings-get、settings-set-preset、settings-set-order、settings-set-colors、settings-set-feature。");
        }

        const std::wstring action = ToLower(arguments.get()[1]);
        if (action == L"version" || action == L"--version") {
            if (argumentCount != 2) Fail(L"版本操作不接受额外参数。");
            PrintVersion();
        } else if (action == L"doctor") {
            if (argumentCount != 2) Fail(L"环境诊断不接受额外参数。");
            RunDoctor();
        } else if (action == L"inspect") {
            if (argumentCount != 3) Fail(L"检查操作只接受一个文件夹参数。");
            InspectFolder(NormalizeFolderPath(arguments.get()[2]));
        } else if (action == L"settings-get") {
            if (argumentCount != 2) Fail(L"读取设置不接受额外参数。");
            PrintSettings();
        } else if (action == L"settings-set-preset") {
            if (argumentCount != 3) Fail(L"切换颜色方案需要一个方案标识。");
            SelectPreset(arguments.get()[2]);
            PrintSettings();
        } else if (action == L"settings-set-order") {
            if (argumentCount != 3) Fail(L"设置排序需要一个逗号分隔的 7 色列表。");
            SetColorOrder(arguments.get()[2]);
        } else if (action == L"settings-set-feature") {
            if (argumentCount != 4) Fail(L"设置开关需要名称和 0/1 两个参数。");
            SetFeature(arguments.get()[2], arguments.get()[3]);
        } else if (action == L"settings-set-colors") {
            if (argumentCount != 3) Fail(L"设置可用颜色需要一个逗号分隔列表。");
            SetEnabledColors(arguments.get()[2]);
        } else if (action == L"apply") {
            if (argumentCount != 4) Fail(L"应用颜色需要颜色和文件夹两个参数。");
            ApplyColor(arguments.get()[2], NormalizeFolderPath(arguments.get()[3]));
        } else if (action == L"restore") {
            if (argumentCount != 3) Fail(L"恢复操作只接受一个文件夹参数。");
            RestoreFolder(NormalizeFolderPath(arguments.get()[2]));
        } else if (action == L"migrate-children") {
            if (argumentCount != 3) Fail(L"颜色属性迁移只接受一个目录参数。");
            MigrateExplorerColorProperties(NormalizeFolderPath(arguments.get()[2]));
        } else if (action == L"migrate-parent") {
            if (argumentCount != 3) Fail(L"同级颜色同步只接受一个文件夹参数。");
            const auto target = NormalizeFolderPath(arguments.get()[2]);
            MigrateExplorerColorProperties(NormalizeFolderPath(ParentFolder(target).wstring()));
        } else {
            Fail(L"未知操作：" + action);
        }
    } catch (const AppError& error) {
        ReportError(error.wide_message());
        exitCode = 1;
    } catch (const std::exception& error) {
        ReportError(L"未预期的运行时错误：" + FromSystemEncoding(error.what()));
        exitCode = 2;
    } catch (...) {
        ReportError(L"发生未知错误。");
        exitCode = 3;
    }

    if (uninitializeCom) {
        CoUninitialize();
    }
    return exitCode;
}
