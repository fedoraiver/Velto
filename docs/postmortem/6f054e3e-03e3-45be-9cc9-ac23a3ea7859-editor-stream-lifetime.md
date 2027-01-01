# A reopened editor could inherit a closed view's image and input

English | [中文](6f054e3e-03e3-45be-9cc9-ac23a3ea7859-editor-stream-lifetime.zh.md)

## Trigger and cause

Close a native editor and reopen it before the next layout pass. The [desktop](../../ui/src/wrapper.rs) could observe the close and return to the same worker generation without dropping the previous stream. At the same size and scale, the old image and queued input could then survive the close. A Windows x64 regression reproduced this with a mailbox whose peer still reported an open stream.

The [worker](../../engine/src/plugins/host/worker/placement.rs) also treated every hidden view as resumable. If the desktop had already closed its end, the hidden popup could keep a reference to the mapping after capture stopped.

## Correction

- Reset the [texture client](../../ui/src/wrapper/texture.rs) on confirmed close. Discard the image, input pass and mailbox together. A stale generation or pending status cannot confirm a close. The [desktop event loop](../../ui/src/main.rs) clears all views on disconnect or a change of project file or project ID.
- On a hidden refresh, pause capture and cancel input. Keep the stream if its desktop endpoint remains open. Otherwise release the popup's reference and remember the retired key so it cannot reconnect. The [capture thread](../../engine/src/plugins/host/worker/capture.rs) drops its own reference before returning its permit. A blocked driver can delay that step.

## Verification and limits

The [headless checks](../../ui/src/wrapper/texture/lifetimes.rs) verify a new nonce after immediate reopen, refusal of stale close reports and release of the retained image. In 64 simulated cycles they also check generation replacement, clearing all views, switching to parameters and losing placement. A painted hidden backdrop may retain an image until the first unpainted pass.

The [worker tests](../../engine/src/plugins/host/worker/surface.rs) simulate 64 hide and resume cycles with early and late writer release. They also fill all 32 thread slots and check that a released slot can be reused. These checks passed on Windows x64. They did not load a vendor editor or measure driver shutdown, process memory or GPU memory. See [frame allocation during tab changes](1c6cbf2f-7158-40d2-92ac-18bc1142a682-editor-frame-budget.md).
