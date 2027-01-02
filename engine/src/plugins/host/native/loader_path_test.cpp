// Standalone Win32 checks. No SDK, plug-in, audio device or window is needed.
#include "loader_path.h"
#undef NDEBUG
#include <cassert>
#include <string>

namespace {
using namespace vst3_loader;

void spelling() {
    assert(ordinary(LR"(\\?\C:\Program Files\Common Files\VST3\RC-20 Retro Color.vst3)"));
    assert(ordinary(L"\\\\?\\d:\\\u97f3\u8272\\FX.vst3\\Contents\\x86_64-win\\FX.vst3"));
    for (auto path : {
        LR"(C:\FX.vst3)", LR"(\\server\share\FX.vst3)", LR"(\\?\UNC\server\share\FX.vst3)",
        LR"(\\.\C:\FX.vst3)", LR"(\\?\Volume{abc}\FX.vst3)", LR"(\\?\GLOBALROOT\Device\FX.vst3)",
        LR"(\\?\C:FX.vst3)", LR"(\\?\1:\FX.vst3)", LR"(\\?\C:\)", LR"(\\?\C:\a\\FX.vst3)",
        LR"(\\?\C:\a/FX.vst3)", LR"(\\?\C:\.\FX.vst3)", LR"(\\?\C:\..\FX.vst3)",
        LR"(\\?\C:\a.\FX.vst3)", LR"(\\?\C:\a \FX.vst3)", LR"(\\?\C:\FX.vst3.)",
        LR"(\\?\C:\FX.vst3 )", LR"(\\?\C:\FX.vst3\)", LR"(\\?\C:\FX.vst3:stream)",
        LR"(\\?\C:\PROGRA~1\FX.vst3)", LR"(\\?\C:\Nul .vst3)", LR"(\\?\C:\COM1\FX.vst3)",
        LR"(\\?\C:\conout$.vst3)", L"\\\\?\\C:\\lpt\u00b2.vst3", L"\\\\?\\C:\\a\tb.vst3",
    }) assert(!ordinary(path));
    std::wstring path = LR"(\\?\C:\a\)";
    path.append(MAX_PATH - 1 - 5 - 5, L'\u97f3');
    path += L".vst3";
    assert(ordinary(path));
    assert(!ordinary(path + L"x"));
    const char malformed[] = "\\\\?\\C:\\\xff.vst3";
    assert(forModule(malformed) == malformed);
}

void identity() {
    FILE_ID_INFO a{}, b{};
    assert(!sameFile(a, b));
    a.VolumeSerialNumber = b.VolumeSerialNumber = 1;
    assert(!sameFile(a, b));
    a.FileId.Identifier[15] = b.FileId.Identifier[15] = 1;
    assert(sameFile(a, b));
    b.FileId.Identifier[15] = 2;
    assert(!sameFile(a, b));
    b = a;
    b.VolumeSerialNumber = 2;
    assert(!sameFile(a, b));
    a.VolumeSerialNumber = b.VolumeSerialNumber = 0;
    assert(!sameFile(a, b));
}

void pinnedImage() {
    // Keep the worker's deny-write/delete sharing mode while checking both names.
    wchar_t exe[MAX_PATH], canonical[MAX_PATH + 4];
    auto size = GetModuleFileNameW(nullptr, exe, MAX_PATH);
    assert(size && size < MAX_PATH);
    auto pin = CreateFileW(exe, GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, 0, nullptr);
    assert(pin != INVALID_HANDLE_VALUE);
    size = GetFinalPathNameByHandleW(pin, canonical, MAX_PATH + 4, FILE_NAME_NORMALIZED);
    assert(size && size < MAX_PATH + 4);
    char original[4 * MAX_PATH];
    assert(WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, canonical, -1,
                               original, sizeof(original), nullptr, nullptr));
    const std::string saved = original;
    assert(forModule(original) == original + 4);
    assert(original == saved);
    assert(forModule(original + 4) == original + 4);
    const auto missing = saved + "\\missing.vst3";
    assert(forModule(missing.c_str()) == missing.c_str());
    assert(CloseHandle(pin));
}

void workerLookup() {
    // Mirror Binary::loaded_vst3 with an already loaded system DLL.
    auto dll = GetModuleHandleW(L"kernel32.dll");
    wchar_t path[MAX_PATH];
    assert(dll);
    auto size = GetModuleFileNameW(dll, path, MAX_PATH);
    assert(size && size < MAX_PATH);
    const auto original = std::wstring(LR"(\\?\)") + path;
    HMODULE found{};
    assert(GetModuleHandleExW(0, original.c_str(), &found));
    assert(found == dll);
    assert(FreeLibrary(found));
}
}

int main() {
    spelling();
    identity();
    pinnedImage();
    workerLookup();
}
