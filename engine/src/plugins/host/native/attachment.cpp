#include "editor.h"
#include "pluginterfaces/gui/iplugviewcontentscalesupport.h"
#include <utility>

using namespace Steinberg;
using Result = EditorResult;

namespace {
#ifdef __APPLE__
const auto platform = kPlatformTypeNSView;
#else
const auto platform = kPlatformTypeHWND;
constexpr float contentScale(UINT dpi, float zoom) {
    return static_cast<float>(dpi) / 96.f * zoom;
}
static_assert(contentScale(144, 1.25f) == 1.875f && contentScale(192, 0.5f) == 1.f);

// A refused scale factor, an unavailable parent and a failed query are all
// different from a view that explicitly has no scaling interface.
bool lacksContentScale(IPlugView* view) try {
    IPlugViewContentScaleSupport* support = nullptr;
    const auto result = view->queryInterface(IPlugViewContentScaleSupport::iid,
                                             reinterpret_cast<void**>(&support));
    if (result == kResultOk && support) support->release();
    return result == kNoInterface && !support;
} catch (...) {
    return false;
}

// Windows binds awareness to the HWND at creation. Keep the same units for
// later vendor-initiated resizes and teardown, even outside a window callback.
class FrameDpiScope {
    DPI_AWARENESS_CONTEXT previous = nullptr;
public:
    explicit FrameDpiScope(HWND frame = nullptr) {
        if (frame && AreDpiAwarenessContextsEqual(GetWindowDpiAwarenessContext(frame),
                                                   DPI_AWARENESS_CONTEXT_UNAWARE))
            useLogicalPixels();
    }
    FrameDpiScope(const FrameDpiScope&) = delete;
    FrameDpiScope& operator=(const FrameDpiScope&) = delete;
    bool useLogicalPixels() {
        previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE);
        return previous != nullptr;
    }
    ~FrameDpiScope() {
        if (previous) SetThreadDpiAwarenessContext(previous);
    }
};
#endif

// A ViewRect can have a nonzero origin. Use its extent in native units.
// Subtract in 64 bits before converting to a platform size.
bool normalize(ViewRect& rect) {
    const auto width = int64_t(rect.right) - rect.left;
    const auto height = int64_t(rect.bottom) - rect.top;
    if (width <= 0 || height <= 0 || width > 16384 || height > 16384) return false;
    rect = {0, 0, int32(width), int32(height)};
    return true;
}
}

Result Editor::open(Vst::IEditController* controller) try {
    if (!onOwner()) return Result::WrongOwner;
    if (opening || view || nativeParent()) return Result::AlreadyOpen;
    if (!controller) return Result::NoController;

    // Query only the already connected controller, and only on an approved
    // open. Some controllers implement IPlugView directly.
    view = owned(controller->createView(Vst::ViewType::kEditor));
    if (!view) view = U::cast<View>(controller);
    if (!view) return Result::NoView;
    opening = true;
    const auto result = attach();
    opening = false;
    if (result != Result::Ok && close() == Result::NativeException)
        return Result::NativeException;
    return result;
} catch (...) {
    opening = false;
    close();
    throw;
}

Result Editor::attach() {
    if (view->isPlatformTypeSupported(platform) != kResultTrue)
        return Result::UnsupportedPlatform;
    const bool resizable = view->canResize() == kResultTrue;
    const auto created = createFrame(resizable);
    if (created != Result::Ok) return created;
#ifdef _WIN32
    // CW_USEDEFAULT decides the actual monitor. Only replace the hidden,
    // unoffered frame, before the vendor can create any child or request a size.
    FrameDpiScope dpi;
    if (frameDpi() > USER_DEFAULT_SCREEN_DPI && lacksContentScale(view.get())) {
        if (!current()) return Result::LostFrame;
        if (!dpi.useLogicalPixels()) return Result::WindowCreation;
        destroyFrame();
        const auto recreated = createFrame(resizable);
        if (recreated != Result::Ok) return recreated;
        if (frameDpi() != USER_DEFAULT_SCREEN_DPI) return Result::WindowCreation;
    }
    if (!current()) return Result::LostFrame;
#endif

    // The frame is still invisible. Count requests from setFrame and the
    // initial scale offer too, even if getSize still returns the old extent.
    frameOffered = true;
    const auto frameResult = view->setFrame(this);
    frameAccepted = frameResult == kResultOk;
    if (!current()) return Result::LostFrame;
    // Fixed views may not implement the resize callback. They must still
    // accept the native parent and supply a bounded size.
    if (!frameAccepted && frameResult != kNotImplemented && frameResult != kResultFalse &&
        frameResult != kNoInterface) return Result::SetFrame;

    scale(frameDpi(), 1.f);
    if (!current()) return Result::LostFrame;
    Result initial = Result::MissingSize;
    Rect rect{};
    if (!resizeSerial) {
        const auto reported = view->getSize(&rect);
        if (!resizeSerial && reported == kResultOk && normalize(rect))
            initial = size(rect, false);
    }
    if (!current()) return Result::LostFrame;
    // Some views cannot measure themselves until they have a parent.
    // Never publish the provisional window size as the vendor's extent.
    attached = view->attached(nativeParent(), platform) == kResultOk;
    if (!current()) return Result::LostFrame;
    if (!attached) return resizeFailure != Result::Ok ? resizeFailure : Result::Attach;
    if (scaleResult != 0) {
        lastDpi = 0;
        scale(frameDpi(), 1.f);
        if (!current()) return Result::LostFrame;
    }
    if (resizeSerial && resizeFailure == Result::Ok) return Result::Ok;
    rect = {};
    const auto reported = view->getSize(&rect);
    if (!current()) return Result::LostFrame;
    if (resizeSerial && resizeFailure == Result::Ok) return Result::Ok;
    if (reported != kResultOk) {
        if (resizeFailure != Result::Ok) return resizeFailure;
        return initial;
    }
    return size(rect, false);
}

#ifdef _WIN32
int32_t Editor::scale(UINT dpi, float zoom) try {
    if (!onOwner() || !current() || !dpi || !(zoom >= 0.25f && zoom <= 8.f))
        return -1;
    if (dpi == lastDpi && zoom == lastZoom) return scaleResult;
    lastDpi = dpi;
    lastZoom = zoom;
    scaleResult = -1;
    auto active = view;
    const auto before = resizeSerial;
    IPlugViewContentScaleSupport* raw = nullptr;
    const auto queried = active->queryInterface(IPlugViewContentScaleSupport::iid,
                                                 reinterpret_cast<void**>(&raw));
    if (queried == kNoInterface || queried == kNotImplemented) return scaleResult = 1;
    if (queried != kResultOk || !raw) return -1;
    auto support = owned(raw);
    if (!current()) return -1;
    const auto result = support->setContentScaleFactor(contentScale(dpi, zoom));
    if (result == kNotImplemented || result == kResultFalse) return scaleResult = 1;
    if (result != kResultOk || !current()) return -1;

    // During opening, attach() reconciles the final size once. Later scale
    // changes must also preserve synchronous resizeView results.
    if (!opening && before == resizeSerial) {
        Rect rect{};
        const auto reported = active->getSize(&rect);
        if (!current() || (before == resizeSerial &&
            (reported != kResultOk || size(rect, false) != Result::Ok))) return -1;
    }
    return scaleResult = 0;
} catch (...) {
    return scaleResult = -1;
}

#endif

Result Editor::size(Rect rect, bool fromView) {
    if (!current() || resizing) return Result::LostFrame;
    if (!normalize(rect)) return fromView ? Result::InvalidResize : Result::InvalidSize;
#ifdef _WIN32
    FrameDpiScope dpi(hwnd);
#endif
    struct Guard {
        bool& flag;
        ~Guard() { flag = false; }
    } guard{resizing};
    resizing = true;
    auto active = view;
    if (!fitClient(rect)) {
        if (!current()) return Result::LostFrame;
        if (fromView) return Result::FitResize;
        return attached ? Result::FitAfter : Result::FitBefore;
    }
    if (!current()) return Result::LostFrame;
    // resizeView needs a synchronous onSize. Do not reenter getSize from
    // that callback, or ask twice when applying a newly measured extent.
    Rect previous{};
    if (fromView || (!opening && attached && (active->getSize(&previous) != kResultOk ||
        !normalize(previous) || previous.right != rect.right || previous.bottom != rect.bottom))) {
        if (!current()) return Result::LostFrame;
        if (active->onSize(&rect) != kResultOk) return Result::OnSize;
    }
    return current() ? Result::Ok : Result::LostFrame;
}

tresult PLUGIN_API Editor::resizeView(View* sender, Rect* rect) {
    if (!onOwner() || !sender || sender != view.get() || !rect || resizing)
        return kResultFalse;
    const auto result = size(*rect, true);
    if (opening) resizeFailure = result;
    if (result != Result::Ok) return kResultFalse;
    ++resizeSerial;
    return kResultOk;
}

Result Editor::close() {
    if (!onOwner()) return Result::WrongOwner;
    if (opening) {
        // A vendor call can run a nested message loop. Let it return before
        // removing the view, including when attached() itself dispatched close.
        cancelled = true;
        return Result::Ok;
    }
    if (!view) return Result::Ok;
#ifdef _WIN32
    FrameDpiScope dpi(ownsFrame() ? hwnd : nullptr);
#endif
    auto previous = std::move(view);
    Result result = Result::Ok;
    // A failed removal must not leave a retained frame or a live window.
    // Never let an SDK exception unwind through the window procedure.
    try {
        if (std::exchange(attached, false) && previous->removed() != kResultOk)
            result = Result::Remove;
    } catch (...) { result = Result::NativeException; }
    try {
        if (frameOffered && previous->setFrame(nullptr) != kResultOk && frameAccepted &&
            result == Result::Ok) result = Result::ClearFrame;
    } catch (...) { result = Result::NativeException; }
    previous.reset();
    destroyFrame();
    frameOffered = frameAccepted = cancelled = composing = false;
    lastDpi = 0;
    lastZoom = 1.f;
    scaleResult = 1;
    resizeSerial = 0;
    resizeFailure = Result::Ok;
    shortcuts.clear();
    return result;
}
