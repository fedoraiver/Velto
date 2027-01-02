#pragma once
#include "bridge.h"
#include "shortcuts.h"
#include "pluginterfaces/base/funknownimpl.h"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#ifdef __APPLE__
#include <thread>
#else
#include "frame_size.h"
#endif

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
#ifdef __APPLE__
    const std::thread::id owner = std::this_thread::get_id();
    bool onOwner() const { return owner == std::this_thread::get_id(); }
    void* cocoaFrame = nullptr;
    void* nativeParent() const;
#else
    const DWORD owner = GetCurrentThreadId();
    bool onOwner() const { return owner == GetCurrentThreadId(); }
    HWND hwnd = nullptr;
    velto_vst3::FrameSize frameSize;
    void* nativeParent() const { return hwnd; }
#endif
    Steinberg::IPtr<View> view;
    bool attached = false, resizing = false, opening = false, cancelled = false;
    bool frameOffered = false, frameAccepted = false;
    EditorResult resizeFailure = EditorResult::Ok;
    Shortcuts shortcuts;
    bool composing = false;
#ifdef _WIN32
    static LRESULT CALLBACK dispatch(HWND, UINT, WPARAM, LPARAM);
#endif
    uint64_t resizeSerial = 0;
    uint32_t lastDpi = 0;
    float lastZoom = 1.f;
    int32_t scaleResult = 1;
    EditorResult createFrame(bool resizable);
    bool ownsFrame() const;
    uint32_t frameDpi() const;
    bool fitClient(Rect);
    void destroyFrame();
    bool current() const { return view && !cancelled && ownsFrame(); }
    EditorResult attach();
    EditorResult size(Rect, bool fromView);
#ifdef _WIN32
    bool eligible() const;
    bool key(const MSG&);
#endif
public:
    ~Editor() override { close(); }
    EditorResult open(Steinberg::Vst::IEditController*);
    int32_t scale(uint32_t dpi, float zoom);
#ifdef __APPLE__
    void* window(uint32_t width, uint32_t height);
#else
    HWND window(uint32_t width, uint32_t height);
#endif
    EditorResult close();
    bool focus();
    bool readRange(const wchar_t* automationId, double minimum, double maximum, double& value) const;
    void inspect(Status&);
    void bindings(uint64_t, const Shortcut*, uint32_t);
    static void pump(const uint32_t& pendingGestures);
    Steinberg::tresult PLUGIN_API resizeView(View*, Rect*) override;
};
