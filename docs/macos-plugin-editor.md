# Native plug-in editors on Apple silicon

English | [中文](macos-plugin-editor.zh.md)

On macOS arm64, the isolated worker uses an AppKit adapter for CLAP and VST2. The adapter builds locally, but real plug-ins still need desktop testing. Use a compatible macOS plug-in. A Windows DLL cannot supply a Cocoa view.

## Open and switch views

1. Start a trusted instrument or effect using the existing desktop workflow. Opening an editor requires a separate decision. Check the instance, generation, module, class and fingerprint before approving each open, including after a reconnect. Declining leaves the processor running.
2. Open the [wrapper](plugin-wrapper.md) for the current instance. **Native** displays an image from the worker. Click an uncovered control before typing. Dragging can continue outside the image until release. Hiding the tab, switching apps or changing views cancels input.
3. Choose **External** for native input, vendor popups or text composition. If the view cannot open, **Parameters** keeps the available controls accessible. Some plug-ins expose no parameters.
4. Save plug-in state explicitly when supported. Opening, placing, zooming and closing an editor leave the project revision and undo history unchanged. Closing ends consent. It does not stop the worker or save a preset.

Wrapper zoom changes the embedded image resolution. The vendor controls the Cocoa view size in points. The worker uses the backing scale of its own window, which can differ from the studio on another display. External keeps the vendor's native size.

## Capabilities and limits

| Format | macOS behavior |
| --- | --- |
| CLAP | Requires a non-floating `cocoa` GUI, lifecycle callbacks, a bounded size and a child view attached to the worker's parent. Floating-only GUIs are unavailable. |
| VST2 | Requires a native Mac instance with an editor flag. The worker checks attachment and size at open. Its main thread services idle and bounded size requests. |
| VST3 | Disabled. The [Cocoa bridge source](../engine/src/plugins/host/native/editor_mac.mm) needs the pinned SDK and a verifiable capability before worker integration. ABI 9 exports alone cannot establish support. |

Read `plugin_hosts.formats` in `list_capabilities` for the host implementation. The CLAP and VST2 adapter reports `editor_api: "cocoa_embedded"`. Check `editor_supported` for the running generation, then `editor_open`, errors and metrics in `list_plugin_editors`. A successful request can still be pending. Neither a launch ticket nor a restored layout authorizes an open. Scripts have no native input channel. Desktop undo forwarding, editor-triggered audio preview and automatic state saving are unavailable in this adapter.

## Process boundary and recovery

The [worker](../engine/src/plugins/host/worker/cocoa.m) owns the window and its content view. The desktop cannot move an `NSView` into its own window across process boundaries. The worker reads pixels only from its own view. It never captures the screen, posts system-wide input or sends an AppKit pointer to the desktop.

The [desktop](../ui/src/wrapper/texture.rs) requests a new stream with a random identifier each time it creates or resizes an image. It sends the identifier through the verified placement path. Only the owner can access [shared memory](../local/src/editor/macos.rs). The worker claims it once and unlinks the name. Each image can hold up to 64 MiB of pixels, and the desktop allows 256 MiB in total. Input uses the existing bounded queue. Coordinates use physical pixels with half-open edges. The desktop checks its layer stack and focus. The [worker](../engine/src/plugins/host/worker/cocoa_placement.rs) checks the foreground process ID, stream, clipping, occlusions and local target before dispatch.

A missing or uniform image, a stalled stream or an unsupported control can return the same editor to **External**. Retry the interaction there. Hardware-accelerated subviews can be incomplete even in a nonblank image. Native tracking loops, complex input methods and some vendor-specific keys require a real window. If restoration fails, the worker closes the view. Use **Parameters** or retry opening it.

## Verification boundary

Silent checks cover [consent](../engine/src/session/plugin_editor/tests.rs), [reconnection](../engine/src/session/plugin_editor/reconnect.rs), [worker replies](../engine/src/plugins/host/ipc/tests.rs), [input and geometry](../engine/src/plugins/host/worker/cocoa.rs), [mailbox ownership](../local/src/editor.rs) and [headless egui gestures](../ui/src/wrapper/texture/tests.rs). They use synthetic data without opening AppKit windows. Real attachment, rendering, focus changes, mixed displays, controls and process loss still require an authorized Mac desktop check. [VST3 capability detection](postmortem/d333842f-beb0-401f-a44c-99a427a2ab13-macos-editor-capability.md) needs separate verification.
