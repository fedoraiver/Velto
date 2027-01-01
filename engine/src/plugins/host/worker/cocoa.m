// Worker-only AppKit adapter. The sole retained object is created here.
// No window number, responder, event or view pointer leaves this process.
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Carbon/Carbon.h>

@interface VeltoEditorFrame : NSObject <NSWindowDelegate>
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic, strong) NSView *root;
@property(nonatomic, weak) NSView *pressed;
@property(nonatomic, weak) NSView *hover;
@property(nonatomic, weak) NSView *target;
@property(nonatomic, strong) NSMutableDictionary<NSNumber *, NSEvent *> *keys;
@property(nonatomic) NSInteger button;
@property(nonatomic) NSPoint lastPoint;
@property(nonatomic) unichar high;
@property(nonatomic) BOOL closing;
@end

@implementation VeltoEditorFrame
- (BOOL)windowShouldClose:(NSWindow *)sender {
    if (sender == self.window) self.closing = YES;
    return NO; // Defer vendor teardown until after the event returns.
}
- (void)windowWillClose:(NSNotification *)note {
    if (note.object == self.window) self.closing = YES;
}
- (BOOL)valid {
    return NSThread.isMainThread && !self.closing && self.window.contentView == self.root
        && self.root.window == self.window && self.window.delegate == self;
}
- (BOOL)owns:(NSView *)view {
    return self.valid && view && view != self.root && view.window == self.window
        && [view isDescendantOf:self.root] && !view.hiddenOrHasHiddenAncestor;
}
@end

// All frames share one worker main thread. A new click revokes the old
// route even when its desktop cancellation is still waiting in another queue.
static __weak VeltoEditorFrame *keyboardOwner;
static bool launched;

static VeltoEditorFrame *frame(void *ref) {
    return (__bridge VeltoEditorFrame *)ref;
}

// No Objective-C exceptions may unwind through a Rust FFI boundary.
#define GUARD @autoreleasepool { @try {
#define END_OR(value) } @catch (NSException *exception) { return value; } }

void *velto_editor_new(bool clap) {
    GUARD
    if (!NSThread.isMainThread) return NULL;
    if (!launched) {
        NSApplication *app = [NSApplication sharedApplication];
        if (![app setActivationPolicy:NSApplicationActivationPolicyAccessory]) return NULL;
        [app finishLaunching];
        launched = true;
    }
    VeltoEditorFrame *f = [VeltoEditorFrame new];
    f.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 640, 480)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    f.window.releasedWhenClosed = NO;
    f.window.title = clap ? @"Velto · CLAP" : @"Velto · VST2";
    f.window.delegate = f;
    f.window.acceptsMouseMovedEvents = YES;
    f.window.restorable = NO;
    f.root = f.window.contentView;
    f.keys = [NSMutableDictionary dictionary];
    f.button = -1;
    [f.window center];
    return f.valid ? (__bridge_retained void *)f : NULL;
    END_OR(NULL)
}

void velto_editor_drop(void *ref) {
    GUARD
    VeltoEditorFrame *f = (__bridge_transfer VeltoEditorFrame *)ref;
    f.window.delegate = nil;
    [f.window orderOut:nil];
    [f.window close];
    END_OR()
}

void *velto_editor_parent(void *ref) {
    GUARD
    VeltoEditorFrame *f = frame(ref);
    return f.valid ? (__bridge void *)f.root : NULL;
    END_OR(NULL)
}

bool velto_editor_size(void *ref, uint32_t width, uint32_t height) {
    GUARD
    VeltoEditorFrame *f = frame(ref);
    if (!f.valid || !width || !height || width > 8192 || height > 8192) return false;
    NSSize size = NSMakeSize(width, height);
    [f.window setContentSize:size];
    return f.valid && NSEqualSizes(size, f.root.bounds.size);
    END_OR(false)
}

bool velto_editor_measure(void *ref, double *out) {
    GUARD
    VeltoEditorFrame *f = frame(ref);
    if (!f.valid || !f.root.subviews.count) return false;
    out[0] = NSWidth(f.root.bounds);
    out[1] = NSHeight(f.root.bounds);
    out[2] = f.window.backingScaleFactor;
    return true;
    END_OR(false)
}

bool velto_editor_visible(void *ref, bool show, bool focus) {
    GUARD
    VeltoEditorFrame *f = frame(ref);
    if (!f.valid || !f.root.subviews.count) return false;
    if (show) {
        if (f.window.miniaturized) [f.window deminiaturize:nil];
        if (focus) {
            if (@available(macOS 14, *)) [NSApp activate];
            else [NSApp activateIgnoringOtherApps:YES];
            [f.window makeKeyAndOrderFront:nil];
        } else {
            [f.window orderFront:nil];
        }
    } else {
        [f.window orderOut:nil];
    }
    return f.valid && f.window.visible == show && (!focus || f.window.keyWindow);
    END_OR(false)
}

bool velto_editor_focused(void *ref) {
    GUARD
    VeltoEditorFrame *f = frame(ref);
    return f.valid && NSApp.active && f.window.visible && f.window.keyWindow;
    END_OR(false)
}

void velto_editor_pump(void) {
    GUARD
    if (!NSThread.isMainThread || !launched || !NSApp) return;
    for (int i = 0; i < 64; ++i) {
        NSEvent *event = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:NSDate.distantPast
            inMode:NSDefaultRunLoopMode dequeue:YES];
        if (!event) break;
        [NSApp sendEvent:event];
    }
    [NSApp updateWindows];
    END_OR()
}

bool velto_editor_front(uint32_t pid) {
    GUARD
    return NSThread.isMainThread && pid && !NSApp.modalWindow &&
        NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == (pid_t)pid;
    END_OR(false)
}

bool velto_editor_copy(void *ref, uint32_t width, uint32_t height, uint8_t *pixels) {
    GUARD
    VeltoEditorFrame *f = frame(ref);
    if (!f.valid || f.window.visible || !f.root.subviews.count || !width || !height
        || (uint64_t)width * height > 16 * 1024 * 1024) return false;
    NSRect bounds = f.root.bounds;
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
        pixelsWide:width pixelsHigh:height bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES
        isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
        bitmapFormat:NSBitmapFormatAlphaFirst | NSBitmapFormatThirtyTwoBitLittleEndian
        bytesPerRow:width * 4 bitsPerPixel:32];
    if (!rep.bitmapData || rep.bytesPerRow != width * 4) return false;
    size_t bytes = (size_t)width * height * 4;
    memset(rep.bitmapData, 0, bytes);
    rep.size = bounds.size;
    [f.root layoutSubtreeIfNeeded];
    [f.root cacheDisplayInRect:bounds toBitmapImageRep:rep];
    if (!f.valid || f.window.visible || !NSEqualRects(bounds, f.root.bounds)) return false;
    // A blank backing store is common for remote layers and GPU views.
    // Never enable a blind input surface for a uniform snapshot.
    const uint8_t *src = rep.bitmapData;
    if (bytes < 8 || !memcmp(src, src + 4, bytes - 4)) return false;
    memcpy(pixels, src, bytes);
    return true;
    END_OR(false)
}

static NSEventModifierFlags flags(uint8_t mods) {
    return ((mods & 1) ? NSEventModifierFlagShift : 0) |
           ((mods & 2) ? NSEventModifierFlagControl : 0) |
           ((mods & 4) ? NSEventModifierFlagOption : 0) |
           ((mods & 8) ? NSEventModifierFlagCommand : 0);
}

static NSEvent *mouse(VeltoEditorFrame *f, NSInteger button, int phase, uint8_t mods, bool twice) {
    static const NSEventType types[3][3] = {
        {NSEventTypeLeftMouseDown, NSEventTypeLeftMouseDragged, NSEventTypeLeftMouseUp},
        {NSEventTypeRightMouseDown, NSEventTypeRightMouseDragged, NSEventTypeRightMouseUp},
        {NSEventTypeOtherMouseDown, NSEventTypeOtherMouseDragged, NSEventTypeOtherMouseUp}
    };
    NSEventType type = button < 0 ? NSEventTypeMouseMoved : types[button][phase];
    return [NSEvent mouseEventWithType:type location:f.lastPoint modifierFlags:flags(mods)
        timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:f.window.windowNumber
        context:nil eventNumber:0 clickCount:twice ? 2 : 1 pressure:phase == 2 ? 0 : 1];
}

static NSEvent *key(VeltoEditorFrame *f, NSEventType type, uint16_t code, NSString *text,
                    NSEventModifierFlags mods, bool repeat) {
    return [NSEvent keyEventWithType:type location:f.lastPoint modifierFlags:mods
        timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:f.window.windowNumber
        context:nil characters:text charactersIgnoringModifiers:text.lowercaseString
        isARepeat:repeat keyCode:code];
}

void velto_editor_cancel(void *ref) {
    GUARD
    VeltoEditorFrame *f = frame(ref);
    if (keyboardOwner == f) keyboardOwner = nil;
    NSView *down = f.pressed;
    NSView *target = f.target;
    NSInteger button = f.button;
    f.hover = f.pressed = f.target = nil;
    f.button = -1;
    f.high = 0;
    NSArray<NSEvent *> *keys = f.keys.allValues;
    [f.keys removeAllObjects];
    if (button >= 0 && [f owns:down]) {
        NSEvent *up = mouse(f, button, 2, 0, false);
        if (button == 0) [down mouseUp:up];
        else if (button == 1) [down rightMouseUp:up];
        else [down otherMouseUp:up];
    }
    for (NSEvent *event in keys) {
        if (![f owns:target]) break;
        [target keyUp:key(f, NSEventTypeKeyUp, event.keyCode, event.characters, 0, false)];
    }
    if (f.valid && !f.window.visible) [f.window makeFirstResponder:nil];
    END_OR()
}

static bool keyboard(VeltoEditorFrame *f, uint8_t kind, uint16_t code, uint8_t mods) {
    NSView *target = f.target;
    if (![f owns:target] || (f.high && kind != 9)) return false;
    if (kind == 11) {
        [target flagsChanged:key(f, NSEventTypeFlagsChanged, 0, @"", flags(mods), false)];
        return true;
    }
    if (kind == 9) {
        if (CFStringIsSurrogateHighCharacter(code) && !f.high) { f.high = code; return true; }
        if (!!f.high != !!CFStringIsSurrogateLowCharacter(code)) return false;
        unichar pair[] = { f.high, code };
        NSString *text = [NSString stringWithCharacters:pair + !f.high length:f.high ? 2 : 1];
        f.high = 0;
        if (![target conformsToProtocol:@protocol(NSTextInputClient)]) return false;
        [(id<NSTextInputClient>)target insertText:text replacementRange:NSMakeRange(NSNotFound, 0)];
        return true;
    }
    // Transport codes are semantic. Use AppKit hardware identifiers only
    // for keys with a known mapping. Text clients receive committed text once.
    static const uint16_t ansi[] = {
        kVK_ANSI_A,kVK_ANSI_B,kVK_ANSI_C,kVK_ANSI_D,kVK_ANSI_E,kVK_ANSI_F,kVK_ANSI_G,
        kVK_ANSI_H,kVK_ANSI_I,kVK_ANSI_J,kVK_ANSI_K,kVK_ANSI_L,kVK_ANSI_M,kVK_ANSI_N,
        kVK_ANSI_O,kVK_ANSI_P,kVK_ANSI_Q,kVK_ANSI_R,kVK_ANSI_S,kVK_ANSI_T,kVK_ANSI_U,
        kVK_ANSI_V,kVK_ANSI_W,kVK_ANSI_X,kVK_ANSI_Y,kVK_ANSI_Z
    };
    static const uint16_t digits[] = {kVK_ANSI_0,kVK_ANSI_1,kVK_ANSI_2,kVK_ANSI_3,kVK_ANSI_4,
        kVK_ANSI_5,kVK_ANSI_6,kVK_ANSI_7,kVK_ANSI_8,kVK_ANSI_9};
    uint16_t vk;
    unichar c = code;
    if (code >= 'A' && code <= 'Z') {
        vk = ansi[code - 'A'];
        if (!(mods & 1)) c += 'a' - 'A';
    } else if (code >= '0' && code <= '9') vk = digits[code - '0'];
    else switch (code) {
        case 8: vk = kVK_Delete; c = NSDeleteCharacter; break;
        case 9: vk = kVK_Tab; break;
        case 13: vk = kVK_Return; break;
        case 27: vk = kVK_Escape; break;
        case 32: vk = kVK_Space; break;
        case 33: vk = kVK_PageUp; c = NSPageUpFunctionKey; break;
        case 34: vk = kVK_PageDown; c = NSPageDownFunctionKey; break;
        case 35: vk = kVK_End; c = NSEndFunctionKey; break;
        case 36: vk = kVK_Home; c = NSHomeFunctionKey; break;
        case 37: vk = kVK_LeftArrow; c = NSLeftArrowFunctionKey; break;
        case 38: vk = kVK_UpArrow; c = NSUpArrowFunctionKey; break;
        case 39: vk = kVK_RightArrow; c = NSRightArrowFunctionKey; break;
        case 40: vk = kVK_DownArrow; c = NSDownArrowFunctionKey; break;
        case 46: vk = kVK_ForwardDelete; c = NSDeleteFunctionKey; break;
        default: return false;
    }
    if (c >= 32 && c < 127 && !(mods & 10) && [target conformsToProtocol:@protocol(NSTextInputClient)])
        return true;
    NSEvent *event = key(f, kind == 7 ? NSEventTypeKeyDown : NSEventTypeKeyUp, vk,
        [NSString stringWithCharacters:&c length:1], flags(mods), kind == 7 && f.keys[@(code)]);
    if (!event) return false;
    if (kind == 7) {
        f.keys[@(code)] = event;
        [target keyDown:event];
    } else {
        [f.keys removeObjectForKey:@(code)];
        [target keyUp:event];
    }
    return true;
}

bool velto_editor_input(void *ref, uint8_t kind, uint16_t code, uint8_t mods, double x, double y) {
    GUARD
    VeltoEditorFrame *f = frame(ref);
    if (!f.valid || f.window.visible || NSApp.modalWindow) return false;
    if (kind == 10) {
        // An exit belongs to the most recent hovered descendant.
        NSView *hover = f.hover;
        f.hover = nil;
        if ([f owns:hover]) {
            NSEvent *exit = [NSEvent enterExitEventWithType:NSEventTypeMouseExited
                location:f.lastPoint modifierFlags:flags(mods) timestamp:NSProcessInfo.processInfo.systemUptime
                windowNumber:f.window.windowNumber context:nil eventNumber:0 trackingNumber:0 userData:NULL];
            [hover mouseExited:exit];
        }
        return f.valid;
    }
    if (kind >= 7) return keyboardOwner == f && keyboard(f, kind, code, mods) && f.valid;
    NSRect b = f.root.bounds;
    NSPoint local = NSMakePoint(NSMinX(b) + x * b.size.width, NSMinY(b) + (1-y) * b.size.height);
    f.lastPoint = [f.root convertPoint:local toView:nil];
    NSView *hit = [f.root hitTest:f.lastPoint];
    if (kind == 5 || kind == 6) {
        if (![f owns:hit]) return false;
        int ticks = (int16_t)code;
        int delta = ticks / 3 ?: (ticks > 0 ? 1 : -1);
        CGEventRef wheel = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitPixel, 2,
            kind == 5 ? delta : 0, kind == 6 ? delta : 0);
        if (!wheel) return false;
        CGEventSetFlags(wheel, (CGEventFlags)flags(mods));
        NSEvent *event = [NSEvent eventWithCGEvent:wheel];
        CFRelease(wheel);
        if (!event) return false;
        [hit scrollWheel:event]; // Never post to the system event queue.
        return f.valid;
    }
    if (kind == 2 || kind == 4) {
        // Native controls can enter a nested tracking loop waiting for real
        // window events. Let the user interact in External in that case.
        if (code > 2 || f.button >= 0 || ![f owns:hit] || [hit isKindOfClass:NSControl.class])
            return false;
        VeltoEditorFrame *previous = keyboardOwner;
        if (previous && (previous != f || previous.target != hit))
            velto_editor_cancel((__bridge void *)previous);
        if (![f owns:hit]) return false;
        keyboardOwner = f;
        f.button = code;
        f.pressed = hit;
        [f.window makeFirstResponder:hit];
        NSResponder *responder = f.window.firstResponder;
        f.target = [responder isKindOfClass:NSView.class] && [f owns:(NSView *)responder]
            ? (NSView *)responder : hit;
    }
    NSView *target = f.button >= 0 ? f.pressed : hit;
    if (![f owns:target]) return false;
    NSInteger button = f.button;
    if (kind == 3 && button != code) return false;
    int phase = kind == 1 ? 1 : (kind == 3 ? 2 : 0);
    NSEvent *event = mouse(f, button, phase, mods, kind == 4);
    if (!event) return false;
    if (phase == 2) { f.button = -1; f.pressed = nil; }
    if (button < 0) { f.hover = target; [target mouseMoved:event]; }
    else if (button == 0) {
        if (!phase) [target mouseDown:event];
        else if (phase == 1) [target mouseDragged:event];
        else [target mouseUp:event];
    } else if (button == 1) {
        if (!phase) [target rightMouseDown:event];
        else if (phase == 1) [target rightMouseDragged:event];
        else [target rightMouseUp:event];
    } else {
        if (!phase) [target otherMouseDown:event];
        else if (phase == 1) [target otherMouseDragged:event];
        else [target otherMouseUp:event];
    }
    return f.valid && !f.window.visible;
    END_OR(false)
}
