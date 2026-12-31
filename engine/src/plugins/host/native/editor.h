#pragma once
#include "bridge.h"
#include "shortcuts.h"
#include "pluginterfaces/base/funknownimpl.h"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include <windows.h>

// Api::editor only. ABI 7 bridges predating these details returned 10 for
// every refusal. Keep in sync with editor_result in native/status.rs.
enum class EditorResult : int32_t {
    NativeException = -1, Ok = 0, NoController = 11, NoView = 12, UnsupportedPlatform = 13,
    WindowClass = 14, WindowCreation = 15, WindowBinding = 16, SetFrame = 17,
    Attach = 18, MissingSize = 19, InvalidSize = 20, FitBefore = 21, FitAfter = 22,
    LostFrame = 23, InvalidResize = 24, FitResize = 25, OnSize = 26,
    AlreadyOpen = 27, Focus = 28, WrongOwner = 29, Ole = 30,
    Remove = 31, ClearFrame = 32, InvalidAction = 33
};

class Editor final : public Steinberg::U::Implements<Steinberg::U::Directly<Steinberg::IPlugFrame>> {
    using View = Steinberg::IPlugView;
    using Rect = Steinberg::ViewRect;
    const DWORD owner = GetCurrentThreadId();
    HWND hwnd = nullptr;
    Steinberg::IPtr<View> view;
    bool attached = false, resizing = false, opening = false, cancelled = false;
    bool frameOffered = false, frameAccepted = false;
    EditorResult resizeFailure = EditorResult::Ok;
    Shortcuts shortcuts;
    bool composing = false;
    static LRESULT CALLBACK dispatch(HWND, UINT, WPARAM, LPARAM);
    uint64_t resizeSerial = 0;
    UINT lastDpi = 0;
    float lastZoom = 1.f;
    int32_t scaleResult = 1;
    EditorResult createFrame(bool resizable);
    bool ownsFrame() const;
    UINT frameDpi() const;
    bool fitClient(Rect);
    void destroyFrame();
    bool current() const { return view && !cancelled && ownsFrame(); }
    EditorResult attach();
    EditorResult size(Rect, bool fromView);
    bool eligible() const;
    bool key(const MSG&);
public:
    ~Editor() override { close(); }
    EditorResult open(Steinberg::Vst::IEditController*);
    int32_t scale(UINT dpi, float zoom);
    HWND window(uint32_t width, uint32_t height);
    EditorResult close();
    bool focus();
    bool readRange(const wchar_t* automationId, double minimum, double maximum, double& value) const;
    void inspect(Status&);
    void bindings(uint64_t, const Shortcut*, uint32_t);
    static void pump(const uint32_t& pendingGestures);
    Steinberg::tresult PLUGIN_API resizeView(View*, Rect*) override;
};
