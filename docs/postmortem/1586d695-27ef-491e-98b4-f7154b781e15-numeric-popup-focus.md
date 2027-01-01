# The numeric popup lost focus before the first keystroke

English | [中文](1586d695-27ef-491e-98b4-f7154b781e15-numeric-popup-focus.zh.md)

## Symptom and cause

On the first click on a pan readout, typing an out-of-range value left the original number visible and never showed **Enter a value in range**. Entering `-4.625` for master gain and clicking **Apply** produced no `set_transport` request.

The [numeric editor](../../ui/src/music_controls/edit.rs) selected the value only in the pass that opened the popup. On first use, egui measured the popup in a hidden pass. The field had focus during measurement and lost it before the first visible frame. The field ID stayed the same and text events arrived, but the field ignored them. With the original value unchanged, the control correctly suppressed a redundant write.

## Fix and verification

Keep a one-time focus request with the draft. In the first visible pass, focus the field and select the full value before the text widget handles input. Later keystrokes continue the edit. The existing range check, cancellation and [confirmation of parameter changes](b6b87a77-1d69-470f-851a-59a977621509-track-drop-snapback.md) still apply.

Two targeted reruns reproduced both failures in the [control tests](../../ui/src/custom_panels/tests/music_controls.rs). A new test typed `-` immediately after opening and `0.625` in the next frame. All three failed before the fix and passed afterward. The new test verified one `set_parameter` with `-0.625` and no second write. The Windows GUI built successfully. The checks used headless egui input. Physical keyboards, input methods and macOS remain unverified.
