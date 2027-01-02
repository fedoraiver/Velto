#pragma once
#include <windows.h>
#include <cstring>
#include <string_view>

namespace vst3_loader {
inline bool deviceName(std::wstring_view part) {
    // Windows recognizes device names even before a space and an extension.
    auto stem = part.substr(0, part.find(L'.'));
    while (!stem.empty() && stem.back() == L' ') stem.remove_suffix(1);
    if (stem.size() < 3 || stem.size() > 7) return false;
    wchar_t upper[7];
    for (size_t i = 0; i < stem.size(); ++i) {
        auto c = stem[i];
        upper[i] = c >= L'a' && c <= L'z' ? static_cast<wchar_t>(c - L'a' + L'A') : c;
    }
    const std::wstring_view name(upper, stem.size());
    if (name == L"CON" || name == L"PRN" || name == L"AUX" || name == L"NUL" ||
        name == L"CONIN$" || name == L"CONOUT$" || name == L"CLOCK$") return true;
    return name.size() == 4 && (name.substr(0, 3) == L"COM" || name.substr(0, 3) == L"LPT") &&
           std::wstring_view(L"0123456789\u00b9\u00b2\u00b3").find(name[3]) != name.npos;
}

inline bool ordinary(std::wstring_view path) {
    if (path.size() < 8 || path.size() >= MAX_PATH + 4 || path.substr(0, 4) != LR"(\\?\)" ||
        path.substr(5, 2) != L":\\") return false;
    auto drive = path[4];
    if (!(drive >= L'A' && drive <= L'Z') && !(drive >= L'a' && drive <= L'z')) return false;
    path.remove_prefix(7);
    for (;;) {
        auto end = path.find(L'\\');
        auto part = path.substr(0, end);
        if (part.empty() || part.back() == L'.' || part.back() == L' ' ||
            part.find_first_of(L"<>:\"/|?*~") != part.npos || deviceName(part)) return false;
        for (auto c : part) if (c < 32) return false;
        if (end == path.npos) return true;
        path.remove_prefix(end + 1);
    }
}

inline bool sameFile(const FILE_ID_INFO& a, const FILE_ID_INFO& b) {
    const FILE_ID_128 empty{};
    return a.VolumeSerialNumber && a.VolumeSerialNumber == b.VolumeSerialNumber &&
           std::memcmp(&a.FileId, &empty, sizeof(empty)) != 0 &&
           std::memcmp(&a.FileId, &b.FileId, sizeof(empty)) == 0;
}

inline bool identify(HANDLE file, FILE_ID_INFO& id) {
    BY_HANDLE_FILE_INFORMATION info{};
    return GetFileInformationByHandle(file, &info) && info.nNumberOfLinks == 1 &&
           !(info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)) &&
           GetFileInformationByHandleEx(file, FileIdInfo, &id, sizeof(id));
}

// Some plug-ins compare their loader path literally against the install directory.
// Borrow the original UTF-8 bytes. The worker keeps its image and parent pins.
inline const char* forModule(const char* path) {
    wchar_t original[MAX_PATH + 4];
    if (std::strncmp(path, R"(\\?\)", 4) ||
        !MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, original, MAX_PATH + 4) ||
        !ordinary(original)) return path;
    const wchar_t root[] = {original[4], L':', L'\\', 0};
    if (GetDriveTypeW(root) != DRIVE_FIXED) return path;

    auto open = [](const wchar_t* name) {
        return CreateFileW(name, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, nullptr, OPEN_EXISTING,
                           FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
    };
    auto pinned = open(original);
    if (pinned == INVALID_HANDLE_VALUE) return path;
    auto dos = open(original + 4);
    FILE_ID_INFO a{}, b{};
    wchar_t resolved[MAX_PATH + 4];
    const auto size = dos == INVALID_HANDLE_VALUE ? 0 :
        GetFinalPathNameByHandleW(dos, resolved, MAX_PATH + 4, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS);
    const bool match = size && size < MAX_PATH + 4 && std::wstring_view(resolved, size) == original &&
                       identify(pinned, a) && identify(dos, b) && sameFile(a, b);
    if (dos != INVALID_HANDLE_VALUE) CloseHandle(dos);
    CloseHandle(pinned);
    return match ? path + 4 : path;
}
}
