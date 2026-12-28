#pragma once
#include "bridge.h"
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
    Key keys[32]{};
    uint32_t count = 0;
    static LRESULT CALLBACK dispatch(HWND, UINT, WPARAM, LPARAM);
    void scale(UINT);
    bool size(Rect, bool);
    void key(const MSG&);
public:
    ~Editor() override { close(); }
    bool open(Steinberg::Vst::IEditController*);
    void close();
    bool focus();
    void inspect(Status&);
    static void pump(const uint32_t& pendingGestures);
    Steinberg::tresult PLUGIN_API resizeView(View*, Rect*) override;
};
