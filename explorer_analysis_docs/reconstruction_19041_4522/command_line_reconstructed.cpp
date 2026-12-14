// Analysis pseudocode for sub_140006918 @ 0x140006918 (547 bytes).
// FACT unless explicitly marked otherwise. Not intended to compile.

#include "private_api_contracts.h"

namespace Explorer19041 {

enum FolderOpenFlags : unsigned {
    OpenNewWindow = 0x01, // set by /N; semantic name is HIGH confidence
    SelectItem    = 0x04, // set by /SELECT
    ExplorerTree  = 0x08, // set by /E; semantic name is HIGH confidence
    ExpandTree    = 0x10, // set by /EXPAND
};

struct ParsedFolderCommand {
    PIDLIST_ABSOLUTE target; // +0x00
    unsigned separate;       // +0x08, set to 1 by /SEPARATE
    unsigned flags;          // +0x0C
    GUID factoryId;          // +0x10; parsed from argument following /FACTORY
};

// Analyst aliases for functions whose bodies/types are not completely recovered.
bool ReadExplorerArgument(PCWSTR commandLine, unsigned index, PWSTR output, size_t cchOutput);
PIDLIST_ABSOLUTE DecodeSharedIdListArgument(PCWSTR commandLine, unsigned index);
PIDLIST_ABSOLUTE ParsePathOrIdList(PCWSTR commandLine, unsigned index);
bool ExpandRootSyntax(void* temporaryRoot, PWSTR inOutArgument);

bool ParseSharedIdListDescriptor(PCWSTR commandLine,
                                 unsigned index,
                                 HANDLE* sharedBlock,
                                 DWORD* ownerProcessId)
{
    // FACT: sub_140234A70. The token must be exactly shaped as
    // :<decimal shared handle>:<decimal owner PID>. StrToIntW is used for
    // both fields, so this is decimal parsing rather than hexadecimal.
    wchar_t token[80]{};
    *sharedBlock = nullptr;
    *ownerProcessId = 0;
    if (!ReadExplorerArgument(commandLine, index, token, 80) || token[0] != L':')
        return false;

    wchar_t* secondColon = StrChrW(token + 1, L':');
    if (!secondColon)
        return false;

    *sharedBlock = reinterpret_cast<HANDLE>(
        static_cast<INT_PTR>(StrToIntW(token + 1)));
    *ownerProcessId = static_cast<DWORD>(StrToIntW(secondColon + 1));
    return true;
}

bool ParseFolderCommandLine(PCWSTR commandLine, ParsedFolderCommand* result)
{
    bool factorySpecified = false;
    bool stopAfterSharedIdList = false;

    if (FAILED(CoInitialize(nullptr)))
        return false;

    for (unsigned i = 1;; ++i) {
        wchar_t token[264]{};
        if (!ReadExplorerArgument(commandLine, i, token, 260))
            break;

        if (CompareStringOrdinal(token, -1, L"/N", -1, TRUE) == CSTR_EQUAL) {
            result->flags |= OpenNewWindow;
            continue;
        }
        if (CompareStringOrdinal(token, -1, L"/EXPAND", -1, TRUE) == CSTR_EQUAL) {
            result->flags |= ExpandTree;
            continue;
        }
        if (CompareStringOrdinal(token, -1, L"/E", -1, TRUE) == CSTR_EQUAL) {
            result->flags |= ExplorerTree;
            continue;
        }
        if (CompareStringOrdinal(token, -1, L"/SELECT", -1, TRUE) == CSTR_EQUAL) {
            result->flags |= SelectItem;
            continue;
        }
        if (CompareStringOrdinal(token, -1, L"/SEPARATE", -1, TRUE) == CSTR_EQUAL) {
            result->separate = 1;
            continue;
        }
        if (CompareStringOrdinal(token, -1, L"/FACTORY", -1, TRUE) == CSTR_EQUAL) {
            if (ReadExplorerArgument(commandLine, ++i, token, 80))
                factorySpecified = PrivateApi::AnalystParseGuidStringFn(/*SHCORE #200*/)(token, &result->factoryId);
            continue;
        }
        if (CompareStringOrdinal(token, -1, L"/ROOT", -1, TRUE) == CSTR_EQUAL) {
            if (!ReadExplorerArgument(commandLine, ++i, token, 260))
                return false;

            // The binary accepts normal parsing names and an /IDLIST transfer form.
            if (CompareStringOrdinal(token, -1, L"/IDLIST", -1, TRUE) == CSTR_EQUAL) {
                result->target = DecodeSharedIdListArgument(commandLine, ++i);
                stopAfterSharedIdList = true;
            } else {
                result->target = ParsePathOrIdList(commandLine, i);
            }
            if (stopAfterSharedIdList)
                break;
            continue;
        }
        if (CompareStringOrdinal(token, -1, L"/IDLIST", -1, TRUE) == CSTR_EQUAL) {
            PIDLIST_ABSOLUTE transferred = DecodeSharedIdListArgument(commandLine, i + 1);
            if (transferred) {
                ILFree(result->target);
                result->target = transferred;
                break;
            }
            if (!result->target)
                return false;
            continue;
        }
        if (CompareStringOrdinal(token, -1, L"/LOADSAVEDWINDOWS", -1, TRUE) == CSTR_EQUAL)
            continue;

        if (!result->target) {
            result->target = ILCreateFromPathW(token);
            if (!result->target) {
                wchar_t currentDirectory[264]{};
                wchar_t combined[264]{};
                GetCurrentDirectoryW(260, currentDirectory);
                if (PathCombineW(combined, currentDirectory, token))
                    result->target = ILCreateFromPathW(combined);
            }
        }
    }

    if (!result->target)
        SHGetFolderLocation(nullptr, CSIDL_PERSONAL, nullptr, 0, &result->target);

    CoUninitialize();
    return result->target != nullptr || factorySpecified;
}

PIDLIST_ABSOLUTE ClonePidlFromSharedBlock(HANDLE sharedBlock, DWORD ownerProcessId)
{
    // FACT/HIGH: sub_140234B6C and SHCORE ordinals 184/186.
    auto* sharedPidl = static_cast<const ITEMIDLIST*>(
        PrivateApi::AnalystLockSharedBlockFn(/*SHCORE #184*/)(sharedBlock, ownerProcessId));
    if (!sharedPidl)
        return nullptr;

    PIDLIST_ABSOLUTE clone = ILCloneFull(sharedPidl);
    PrivateApi::AnalystUnlockSharedBlockFn(/*SHCORE #186*/)(sharedPidl);
    return clone;
}

PIDLIST_ABSOLUTE DecodeSharedIdListArgument(PCWSTR commandLine, unsigned index)
{
    HANDLE sharedBlock = nullptr;
    DWORD ownerProcessId = 0;
    if (!ParseSharedIdListDescriptor(commandLine, index, &sharedBlock, &ownerProcessId))
        return nullptr;
    return ClonePidlFromSharedBlock(sharedBlock, ownerProcessId);
}

void ReleaseTransferredIdListArgument(HANDLE sharedBlock, DWORD ownerProcessId)
{
    // FACT/HIGH: sub_140234BC4 locates every /IDLIST argument and invokes
    // SHCORE ordinal 187 after the request has been consumed.
    PrivateApi::AnalystFreeSharedBlockFn(/*SHCORE #187*/)(sharedBlock, ownerProcessId);
}


void ReleaseAllTransferredIdListArguments(PCWSTR commandLine)
{
    // FACT: sub_140234BC4 scans the command line again during WinMain cleanup.
    for (unsigned index = 1;; ++index) {
        wchar_t token[264]{};
        if (!ReadExplorerArgument(commandLine, index, token, 260))
            break;
        if (StrCmpICW(token, L"/IDLIST") == 0) {
            HANDLE sharedBlock = nullptr;
            DWORD ownerProcessId = 0;
            if (ParseSharedIdListDescriptor(commandLine, ++index,
                                            &sharedBlock, &ownerProcessId)) {
                ReleaseTransferredIdListArgument(sharedBlock, ownerProcessId);
            }
        }
    }
}

} // namespace Explorer19041
