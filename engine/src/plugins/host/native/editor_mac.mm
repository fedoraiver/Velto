// ABI 8 view implementation for the isolated bridge. The Rust host still
// refuses VST3 editor requests until it can distinguish this bridge from
// an ABI-compatible headless build before advertising editor support.
#import <AppKit/AppKit.h>
#include "editor.h"

@interface VeltoVstFrame : NSObject <NSWindowDelegate>
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic, strong) NSView *parent;
@property(nonatomic) BOOL closing;
@end

@implementation VeltoVstFrame
- (BOOL)windowShouldClose:(NSWindow *)window {
    if (window == self.window) self.closing = YES;
    return NO;
}
- (void)windowWillClose:(NSNotification *)note {
    if (note.object == self.window) self.closing = YES;
}
@end

static VeltoVstFrame *frame(void *value) {
    return (__bridge VeltoVstFrame *)value;
}

EditorResult Editor::createFrame(bool) {
    if (!onOwner() || !NSThread.isMainThread) return EditorResult::WrongOwner;
    @autoreleasepool {
        [NSApplication sharedApplication];
        auto f = [VeltoVstFrame new];
        f.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 640, 480)
            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        if (!f.window) return EditorResult::WindowCreation;
        f.window.releasedWhenClosed = NO;
        f.window.restorable = NO;
        f.window.title = @"Velto · VST3";
        f.window.delegate = f;
        f.parent = f.window.contentView;
        [f.window center];
        cocoaFrame = (__bridge_retained void *)f;
        return ownsFrame() ? EditorResult::Ok : EditorResult::WindowBinding;
    }
}

bool Editor::ownsFrame() const {
    if (!onOwner() || !NSThread.isMainThread || !cocoaFrame) return false;
    auto f = frame(cocoaFrame);
    return !f.closing && f.window.delegate == f && f.parent &&
        f.parent.window == f.window && f.window.contentView == f.parent;
}

void* Editor::nativeParent() const {
    return ownsFrame() ? (__bridge void *)frame(cocoaFrame).parent : nullptr;
}

uint32_t Editor::frameDpi() const {
    return ownsFrame() ? uint32_t(96. * frame(cocoaFrame).window.backingScaleFactor) : 0;
}

bool Editor::fitClient(Rect rect) {
    if (!ownsFrame() || rect.right < 1 || rect.bottom < 1 || rect.right > 8192 || rect.bottom > 8192)
        return false;
    auto f = frame(cocoaFrame);
    NSSize size = NSMakeSize(rect.right, rect.bottom);
    [f.window setContentSize:size];
    return ownsFrame() && NSEqualSizes(f.parent.bounds.size, size);
}

void Editor::destroyFrame() {
    auto f = (__bridge_transfer VeltoVstFrame *)cocoaFrame;
    cocoaFrame = nullptr;
    f.window.delegate = nil;
    [f.window orderOut:nil];
    [f.window close];
}

int32_t Editor::scale(uint32_t dpi, float zoom) {
    // macOS IPlugView uses points. Never multiply a vendor scale request by Retina.
    if (!current() || !dpi || !(zoom >= 0.25f && zoom <= 8.f)) return -1;
    return scaleResult = 1;
}

void* Editor::window(uint32_t width, uint32_t height) {
    if (!current() || !attached || opening || !frame(cocoaFrame).parent.subviews.count) return nullptr;
    if (width || height) {
        if (!width || !height || width > 8192 || height > 8192 ||
            view->canResize() != Steinberg::kResultTrue ||
            size({0, 0, int32_t(width), int32_t(height)}, false) != EditorResult::Ok) return nullptr;
    }
    return current() ? (__bridge void *)frame(cocoaFrame).window : nullptr;
}

bool Editor::focus() {
    if (!window(0, 0) || !frame(cocoaFrame).window.visible) return false;
    [frame(cocoaFrame).window makeKeyAndOrderFront:nil];
    return current() && frame(cocoaFrame).window.keyWindow;
}

void Editor::inspect(Status& status) {
    if (!view || opening) return;
    if (!window(0, 0)) {
        close();
        return;
    }
    status.open = 1;
    status.focused = NSApp.active && frame(cocoaFrame).window.keyWindow;
    status.text = status.focused;
}
