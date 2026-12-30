#pragma once
#include "bridge.h"
#include "shortcuts.h"
#include "pluginterfaces/base/funknownimpl.h"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include <windows.h>

class Editor final : public Steinberg::U::Implements<Steinberg::U::Directly<Steinberg::IPlugFrame>> {
    using View = Steinberg::IPlugView;
    using Rect = Steinberg::ViewRect;
    HWND hwnd = nullptr;
    Steinberg::IPtr<View> view;
    bool attached = false, resizing = false;
    Shortcuts shortcuts;
    bool composing = false;
    static LRESULT CALLBACK dispatch(HWND, UINT, WPARAM, LPARAM);
    uint64_t resizeSerial = 0;
    UINT lastDpi = 0;
    float lastZoom = 1.f;
    int32_t scaleResult = 1;
    bool size(Rect, bool);
    bool eligible() const;
    bool key(const MSG&);
public:
    ~Editor() override { close(); }
    bool open(Steinberg::Vst::IEditController*);
    int32_t scale(UINT dpi, float zoom);
    HWND window(uint32_t width, uint32_t height);
    void close();
    bool focus();
    bool readRange(const wchar_t* automationId, double minimum, double maximum, double& value) const;
    void inspect(Status&);
    void bindings(uint64_t, const Shortcut*, uint32_t);
    static void pump(const uint32_t& pendingGestures);
    Steinberg::tresult PLUGIN_API resizeView(View*, Rect*) override;
};
