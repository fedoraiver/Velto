# Unchanged editor pixels trigger full texture updates

English | [中文](915b70f7-6fee-48ec-9031-d58ef63920b1-editor-texture-updates.zh.md)

## Trigger and cause

A stationary plug-in view could publish the same pixels repeatedly. A small change to a control also made the [desktop](../../ui/src/wrapper/texture.rs) replace the entire texture. Before `bfe3487a`, the worker advanced one sequence for every valid publication. The reader copied and converted the complete image whenever that sequence changed.

## Correction

The [worker](../../engine/src/plugins/host/worker/capture.rs) still reads the captured image back from D3D11. The [transfer code](../../local/src/editor/transfer.rs) compares visible row bytes under the frame lock, ignoring row padding. It rechecks the capture epoch before copying. The slot retains the complete image. The worker writes the rectangle around each change and merges its bounds with any unread changes. The desktop can skip intermediate frames and still update the same texture in full client coordinates, even outside the current clip. A first read, a stale base or invalid bounds requires a full copy.

Keep capture health separate from the image sequence. A fresh valid frame with identical pixels advances the worker's capture count without changing the image sequence. The [delivery policy](../../engine/src/plugins/host/worker/capture_policy.rs) permits one retry of a pending frame on an empty poll. Repeated empty polls cannot reuse the displayed image to satisfy the input watchdog. See [desktop composition and recovery](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.md) and [editor stream lifetime](6f054e3e-03e3-45be-9cc9-ac23a3ea7859-editor-stream-lifetime.md).

## Verification and limits

On Windows x64, an isolated replay used the mailbox and `Live::update` from both versions with the same [five-pass fixture](../../ui/src/wrapper/texture/tests.rs). For a 200 × 100 image the previous path submitted five full egui updates totaling 100,000 pixels. The new path submitted three updates totaling 20,067 pixels. After the full first image, the desktop sent an 11 × 6 rectangle and then one pixel. The integrated `texture_transfer_` tests passed, including [padding, cancellation and full-copy fallback](../../local/src/editor.rs).

These counts describe egui texture deltas. They leave GPU calls, driver readback time, CPU comparison cost and vendor repaint behavior unmeasured. Distant changes can still span the full image.
