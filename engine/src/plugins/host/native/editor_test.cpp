// Link the production attachment code against an in-memory frame. No actual
// windows, vendor modules, worker, message pump or processing are involved.
#include "editor.h"
#include "capture.h"
#include "pluginterfaces/gui/iplugviewcontentscalesupport.h"
#include <cstring>
#undef NDEBUG
#include <cassert>

using namespace Steinberg;
using namespace Steinberg::Vst;

namespace {
struct Frame {
    Editor* owner{};
    ViewRect client{};
    int created{}, destroyed{}, fits{};
    bool failFit{};
    UINT dpi = 144;
    DPI_AWARENESS_CONTEXT creation{};
    bool failReplacement{};
} frame;
}

EditorResult Editor::createFrame(bool) {
    assert(!frame.owner);
    frame.creation = GetThreadDpiAwarenessContext();
    if (frame.failReplacement &&
        AreDpiAwarenessContextsEqual(frame.creation, DPI_AWARENESS_CONTEXT_UNAWARE))
        return EditorResult::WindowCreation;
    frame.owner = this;
    ++frame.created;
    hwnd = reinterpret_cast<HWND>(&frame);
    frame.client = {0, 0, 640, 480};
    return EditorResult::Ok;
}
bool Editor::ownsFrame() const {
    return frame.owner == this && hwnd == reinterpret_cast<HWND>(&frame);
}
UINT Editor::frameDpi() const {
    return AreDpiAwarenessContextsEqual(frame.creation, DPI_AWARENESS_CONTEXT_UNAWARE)
        ? 96u : frame.dpi;
}
bool Editor::fitClient(Rect r) {
    assert(ownsFrame() && !r.left && !r.top);
    assert(r.right > 0 && r.right <= 16384 && r.bottom > 0 && r.bottom <= 16384);
    ++frame.fits;
    if (frame.failFit) return false;
    frame.client = r;
    return true;
}
void Editor::destroyFrame() {
    if (hwnd) {
        assert(ownsFrame());
        frame.owner = nullptr;
        ++frame.destroyed;
        hwnd = nullptr;
    }
}

namespace {
using VendorBase = U::Implements<U::Directly<IEditController, IPlugView, IPlugViewContentScaleSupport>>;
struct Vendor final : VendorBase {
    tresult scaleQuery = kResultOk;
    tresult PLUGIN_API queryInterface(const TUID iid, void** obj) override {
        if (scaleQuery != kResultOk && FUnknownPrivate::iidEqual(iid, IPlugViewContentScaleSupport::iid)) {
            *obj = nullptr;
            return scaleQuery;
        }
        return VendorBase::queryInterface(iid, obj);
    }
    enum class Resize { Never, SetFrame, Scale, Attach };
    Resize resize = Resize::Never;
    IPtr<IPlugFrame> parent;
    ViewRect before{}, after{32, -10, 932, 590}, request{0, 0, 1234, 567};
    tresult setResult = kResultOk, attachResult = kResultOk, platform = kResultTrue;
    bool direct{}, mounted{}, requireParent{}, failBefore{}, failAfter{}, refuseResize{};
    bool closeOnAttach{}, rejectRemove{}, throwOnRemove{};
    int created{}, frames{}, cleared{}, attempts{}, removedCount{}, scales{}, sizes{};

    IPlugView* PLUGIN_API createView(FIDString name) override {
        assert(!std::strcmp(name, ViewType::kEditor) && !mounted && !parent);
        ++created;
        if (direct) return nullptr;
        addRef();
        return this;
    }
    tresult PLUGIN_API isPlatformTypeSupported(FIDString type) override {
        assert(!std::strcmp(type, kPlatformTypeHWND));
        return platform;
    }
    tresult PLUGIN_API setFrame(IPlugFrame* f) override {
        if (!f) {
            assert(!mounted);
            ++cleared;
            parent.reset();
            return kResultOk;
        }
        ++frames;
        if (setResult == kResultOk) parent = f;
        return resize == Resize::SetFrame ? parent->resizeView(this, &request) : setResult;
    }
    tresult PLUGIN_API setContentScaleFactor(float factor) override {
        ++scales;
        assert(factor == 1.5f);
        if (requireParent && !mounted) return kResultFalse;
        return resize == Resize::Scale ? parent->resizeView(this, &request) : kResultOk;
    }
    tresult PLUGIN_API attached(void* window, FIDString type) override {
        assert(AreDpiAwarenessContextsEqual(frame.creation, GetThreadDpiAwarenessContext()));
        assert(window == &frame && !std::strcmp(type, kPlatformTypeHWND));
        assert(!mounted && (parent || setResult != kResultOk));
        ++attempts;
        if (resize == Resize::Attach && parent->resizeView(this, &request) != kResultOk)
            return kResultFalse;
        if (closeOnAttach) frame.owner->close();
        mounted = attachResult == kResultOk;
        return attachResult;
    }
    tresult PLUGIN_API removed() override {
        assert(mounted && (parent || setResult != kResultOk));
        mounted = false;
        ++removedCount;
        if (throwOnRemove) throw 1;
        return rejectRemove ? kResultFalse : kResultOk;
    }
    tresult PLUGIN_API getSize(ViewRect* rect) override {
        if (mounted ? failAfter : failBefore) return kResultFalse;
        *rect = mounted ? after : before;
        return kResultOk;
    }
    tresult PLUGIN_API onSize(ViewRect* rect) override {
        assert(!rect->left && !rect->top && rect->right == frame.client.right &&
               rect->bottom == frame.client.bottom);
        ++sizes;
        // A recursive request must not spin or invalidate the outer resize.
        assert(parent->resizeView(this, rect) == kResultFalse);
        return refuseResize ? kResultFalse : kResultOk;
    }
    tresult PLUGIN_API canResize() override { return kResultFalse; }
    tresult PLUGIN_API checkSizeConstraint(ViewRect*) override { return kResultFalse; }
    tresult PLUGIN_API onFocus(TBool) override { return kResultFalse; }
    tresult PLUGIN_API onWheel(float) override { return kResultFalse; }
    tresult PLUGIN_API onKeyDown(char16, int16, int16) override { return kResultFalse; }
    tresult PLUGIN_API onKeyUp(char16, int16, int16) override { return kResultFalse; }

    // The running controller already exists. Reopening must never reinitialize
    // it, restore a preset, or manufacture parameter edits.
    tresult PLUGIN_API initialize(FUnknown*) override { assert(false); return kResultFalse; }
    tresult PLUGIN_API terminate() override { assert(false); return kResultFalse; }
    tresult PLUGIN_API setComponentState(IBStream*) override { assert(false); return kResultFalse; }
    tresult PLUGIN_API setState(IBStream*) override { assert(false); return kResultFalse; }
    tresult PLUGIN_API getState(IBStream*) override { assert(false); return kResultFalse; }
    int32 PLUGIN_API getParameterCount() override { return 0; }
    tresult PLUGIN_API getParameterInfo(int32, ParameterInfo&) override { return kResultFalse; }
    tresult PLUGIN_API getParamStringByValue(ParamID, ParamValue, String128) override { return kResultFalse; }
    tresult PLUGIN_API getParamValueByString(ParamID, TChar*, ParamValue&) override { return kResultFalse; }
    ParamValue PLUGIN_API normalizedParamToPlain(ParamID, ParamValue v) override { return v; }
    ParamValue PLUGIN_API plainParamToNormalized(ParamID, ParamValue v) override { return v; }
    ParamValue PLUGIN_API getParamNormalized(ParamID) override { return 0; }
    tresult PLUGIN_API setParamNormalized(ParamID, ParamValue) override { assert(false); return kResultFalse; }
    tresult PLUGIN_API setComponentHandler(IComponentHandler*) override { assert(false); return kResultFalse; }
};

static void frameAwareness(Editor& editor) {
    using Result = EditorResult;
    const auto caller = GetThreadDpiAwarenessContext();
    auto unchanged = [caller] {
        assert(AreDpiAwarenessContextsEqual(caller, GetThreadDpiAwarenessContext()));
    };
    for (auto query : {kNoInterface, kNotImplemented, kInvalidArgument, kResultOk}) {
        auto v = owned(new Vendor);
        v->scaleQuery = query;
        v->requireParent = true;
        assert(editor.open(v) == Result::Ok);
        const auto expected = query == kNoInterface ? DPI_AWARENESS_CONTEXT_UNAWARE : caller;
        assert(AreDpiAwarenessContextsEqual(frame.creation, expected));
        assert(v->scales == (query == kResultOk ? 2 : 0));
        assert(editor.scale(144, 1.f) == (query == kResultOk ? 0 : query == kInvalidArgument ? -1 : 1));
        unchanged();
        assert(editor.close() == Result::Ok && !v->parent && !frame.owner);
        unchanged();
    }
    auto v = owned(new Vendor);
    v->scaleQuery = kNoInterface;
    frame.failReplacement = true;
    assert(editor.open(v) == Result::WindowCreation && !v->frames && !frame.owner);
    unchanged();
    frame.failReplacement = false;
    v->attachResult = kResultFalse;
    assert(editor.open(v) == Result::Attach && !v->parent && !frame.owner);
    unchanged();
    v->attachResult = kResultOk;
    frame.dpi = 96;
    assert(editor.open(v) == Result::Ok);
    assert(AreDpiAwarenessContextsEqual(frame.creation, caller));
    assert(editor.close() == Result::Ok && !frame.owner);
    frame.dpi = 144;
    unchanged();
}
}

static void captureVerifierLifetime() {
    struct Probe {
        int* destroyed{};
        int value{};
        ~Probe() { ++*destroyed; }
    };
    int created = 0, destroyed = 0, restored = 0;
    Probe* queued = nullptr;
    auto initialize = [&](Probe& probe) {
        ++created;
        probe.destroyed = &destroyed;
        queued = &probe;
        return true;
    };
    {
        velto_vst3::CaptureVerifier<Probe> owner;
        int requested = 0;
        const auto restore = [&](Probe& probe, bool reused) {
            assert(reused == (restored != 0));
            assert(&probe == queued);
            ++restored;
            // Simulate a provider returning old bytes on the final call.
            if (requested != 128) probe.value = requested;
            return probe.value == requested;
        };
        for (; requested < 128; ++requested) {
            assert(owner.verify(true, initialize, restore));
            // Dispatch work queued by initialize after capture returns.
            assert(!destroyed && queued->value == requested);
        }
        assert(created == 1 && restored == 128);
        assert(!owner.verify(false, initialize, restore));
        assert(restored == 128);
        assert(!owner.verify(true, initialize, restore));
        requested = 127;
        assert(!owner.verify(true, initialize, restore));
        assert(created == 1 && restored == 129 && !destroyed);
    }
    assert(destroyed == 1);
    {
        velto_vst3::CaptureVerifier<Probe> owner;
        const auto unexpected = [](Probe&, bool) { assert(false); return false; };
        const auto fail = [&](Probe& probe) {
            initialize(probe);
            assert(!owner.verify(false, initialize, unexpected));
            return false;
        };
        assert(!owner.verify(false, fail, unexpected));
        assert(!owner.verify(false, initialize, unexpected));
        assert(created == 2 && destroyed == 1);
    }
    assert(destroyed == 2);
}

static void captureNotifications() {
    uint32_t queued = 2;
    bool first = true, second = true;
    int reads = 0;
    auto capture = [&](uint32_t mode, bool& pending, int32_t result) {
        return velto_vst3::captureState(mode, false, pending, queued, [&] {
            ++reads;
            if (mode == 1) assert(pending);
            return result;
        });
    };
    assert(capture(0, first, 0) == 1);
    assert(capture(2, first, 0) == -1);
    assert(reads == 0 && first && queued == 2);
    assert(capture(1, first, 1) == 1);
    assert(first && queued == 2);
    // An unreadable state must leave the live editor available for manual
    // retry, without replaying this gesture or consuming the other editor's.
    assert(capture(1, first, -1) == -1);
    assert(!first && second && queued == 1);
    assert(capture(1, first, 0) == 1 && reads == 2);
    assert(capture(0, first, 0) == 0 && queued == 1);
    assert(capture(1, second, 0) == 0);
    assert(!second && queued == 0 && reads == 4);
}

int main() {
    captureVerifierLifetime();
    captureNotifications();
    using Result = EditorResult;
    auto editor = owned(new Editor);
    assert(editor->open(nullptr) == Result::NoController);
    const auto previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    assert(previous);
    frameAwareness(*editor.get());
    {
        auto v = owned(new Vendor);
        v->failBefore = true;
        v->requireParent = true;
        v->setResult = kNotImplemented;
        for (bool direct : {false, true}) {
            v->direct = direct;
            assert(editor->open(v) == Result::Ok);
            assert(frame.client.right == 900 && frame.client.bottom == 600);
            assert(editor->open(v) == Result::AlreadyOpen);
            assert(editor->close() == Result::Ok);
            assert(!v->parent && !frame.owner);
        }
        assert(v->created == 2 && v->attempts == 2 && v->scales == 4);
        assert(v->removedCount == 2 && v->cleared == 2);
    }
    for (auto phase : {Vendor::Resize::SetFrame, Vendor::Resize::Scale, Vendor::Resize::Attach}) {
        auto v = owned(new Vendor);
        v->before = {0, 0, 400, 300};
        v->resize = phase;
        assert(editor->open(v) == Result::Ok);
        assert(v->sizes == 1 && frame.client.right == 1234 && frame.client.bottom == 567);
        assert(editor->close() == Result::Ok);
        assert(v->removedCount == 1 && v->cleared == 1);
    }
    {
        auto v = owned(new Vendor);
        v->before = {-30, 10, 770, 410};
        v->failAfter = true;
        v->closeOnAttach = true;
        assert(editor->open(v) == Result::LostFrame);
        assert(v->removedCount == 1 && !v->parent && !frame.owner);
        v->closeOnAttach = false;
        assert(editor->open(v) == Result::Ok);
        assert(frame.client.right == 800 && frame.client.bottom == 400);
        auto other = owned(new Vendor);
        assert(editor->resizeView(other, &v->request) == kResultFalse);
        assert(!v->sizes && frame.client.right == 800);
        v->rejectRemove = true;
        assert(editor->close() == Result::Remove);
        assert(!frame.owner && !v->parent && v->removedCount == 2);
        assert(editor->resizeView(v, &v->request) == kResultFalse);
        v->rejectRemove = v->failAfter = false;
        v->throwOnRemove = true;
        assert(editor->open(v) == Result::Ok);
        assert(editor->close() == Result::NativeException);
        assert(!v->parent && !frame.owner);
        v->throwOnRemove = false;
        assert(editor->open(v) == Result::Ok);
        assert(frame.client.right == 900 && frame.client.bottom == 600);
        assert(editor->close() == Result::Ok);
    }
    {
        auto v = owned(new Vendor);
        v->platform = kResultFalse;
        assert(editor->open(v) == Result::UnsupportedPlatform);
        assert(!v->frames && !v->attempts && !frame.owner);
        v->platform = kResultTrue;
        v->setResult = kInvalidArgument;
        assert(editor->open(v) == Result::SetFrame);
        assert(!v->attempts && !v->parent && !frame.owner);
        v->setResult = kResultFalse;
        v->attachResult = kResultFalse;
        assert(editor->open(v) == Result::Attach);
        assert(!v->removedCount && !v->parent && !frame.owner);
        v->attachResult = kResultOk;
        v->failAfter = true;
        assert(editor->open(v) == Result::MissingSize);
        assert(v->removedCount == 1 && !v->parent && !frame.owner);
        v->failAfter = false;
        v->after = {INT32_MIN, 0, INT32_MAX, 200};
        assert(editor->open(v) == Result::InvalidSize);
        assert(v->removedCount == 2 && !frame.owner);
        v->after = {0, 0, 500, 400};
        frame.failFit = true;
        assert(editor->open(v) == Result::FitAfter);
        frame.failFit = false;
        v->setResult = kResultOk;
        v->resize = Vendor::Resize::Attach;
        v->refuseResize = true;
        assert(editor->open(v) == Result::OnSize);
        assert(!v->parent && !frame.owner);
        v->refuseResize = false;
        v->request.right = 16385;
        assert(editor->open(v) == Result::InvalidResize);
        v->resize = Vendor::Resize::Never;
        assert(editor->open(v) == Result::Ok);
        assert(frame.client.right == 500 && frame.client.bottom == 400);
        assert(editor->close() == Result::Ok && v->frames == v->cleared);
    }
    assert(frame.created == frame.destroyed && !frame.owner);
    assert(SetThreadDpiAwarenessContext(previous));
}
