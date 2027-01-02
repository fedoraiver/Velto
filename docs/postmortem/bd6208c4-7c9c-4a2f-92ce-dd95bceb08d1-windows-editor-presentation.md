# Preserve native interaction while compositing Windows editor previews

English | [中文](bd6208c4-7c9c-4a2f-92ce-dd95bceb08d1-windows-editor-presentation.zh.md)

## Requirement change and failure mode

During a move or zoom the studio must be able to draw over the vendor view. When editing, the original window must receive real clicks, keyboard input and text composition. A frame that was copied successfully proves nothing about native hit testing. The earlier [JUCE hit-test fix](4529212c-1a57-4d32-8301-8ab311257b1e-juce-window-hit.md) used a class-specific path. Other editors still depended on synthesized events. The previous mailbox used the same slot for native visibility and shared texture ownership, preventing background capture while showing a native window.

## Design and recovery

The [Rust library](../../plugin-view/src/lib.rs) separates a per-stream presentation grant from the GPU fence. The studio revokes the grant before sending a changed layout. The [worker](../../engine/src/plugins/host/worker/direct.rs) checks the frame, foreground, placement, clip and stacking order before acknowledging native visibility. The [region calculation](../../plugin-view/src/region.rs) rounds the visible area inward and overlay holes outward. No vendor framework or graphics API needs to be identified.

The [capture thread](../../engine/src/plugins/host/worker/capture.rs) targets the worker's own window. A read-only [preview](../../ui/src/wrapper/texture.rs) can keep updating during movement. Only an idle editor with a current preview request and the studio in front can be kept visible under an application cloak for capture. A stable native popup stays with its owner. On suspension, the worker cancels mouse capture held by the frame or its same-thread children before hiding it. No preview input is replayed. Missing frames do not prevent a confirmed native placement. A GPU copy failure retires the shared slot without restarting the editor. The studio can keep its last private image or use a CPU upload. See also [verified wrapper zoom](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.md).

## Verification and limits

The initial desktop run failed six assertions that required input forwarding. On Windows the replacement [headless tests](../../ui/src/wrapper/texture/tests/interaction.rs) check that key presses, clipboard, dragging and stale input never reach the preview. Other platforms keep their original forwarding expectations. The [mailbox tests](../../local/src/editor/shared.rs) exercise revocation while a GPU read is outstanding. The library tests bound retries when retiring captures hold all permits. All 13 editor mailbox tests and three library tests passed on Windows. The [desktop handoff test](../../ui/src/wrapper/texture/tests.rs) compares successive images and grants on the same stream. The Windows rerun passed 126 wrapper tests and 50 worker surface tests. The process-wide memory budget test remained ignored and the timing benchmark was excluded.

These checks use simulated frames. Real WGC and GPU synchronization, capture indicators, vendor menus, IME, monitor changes and the appearance of accelerated editors need separate verification. This change does not establish the cause of a blank vendor view. The macOS implementation was outside this change.

## On-demand capture and the system border

A user reported a pink outline around a stationary Ample Guitar M editor. Each successful native placement used to call the capture path, so a session could remain open even while nothing moved. The screenshot shows the outline. It cannot establish whether capture caused it or identify its source.

The [desktop](../../ui/src/wrapper.rs) now requests a short lease per wrapper. The request ends when there is no relevant gesture, drag over the editor or layout change, or when the view retires. A cancelled drag cannot restart a preview until a fresh press. The capture thread checks the 500 ms deadline independently if the desktop stops renewing it. On cancellation it leaves the capture loop and closes the session. The reader keeps the named texture handle across gestures until the shared slot retires or the stream ends. A producer must finish its GPU write or retire the slot before another producer can take over. A new request can start capture again even if only the producer saw the previous request expire.

Where supported, the [Windows backend](../../plugin-view/src/win32.rs) asynchronously requests [Borderless access](https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscaptureaccess.requestaccessasync) on the worker's first capture demand. Only an allowed result permits a session to request border removal. Denial, a missing interface or a setter failure leaves system behavior in place. Packaged apps must declare graphicsCaptureWithoutBorder. Other capture clients can still require a border.

Five library checks and 14 editor mailbox checks passed on Windows, including the permission gate, cancellation, expiry and a new capture request during an outstanding GPU read. Simulations cannot establish system consent or absence of an on-screen border. Live verification must distinguish Velto's session from the test tool's own window capture.
