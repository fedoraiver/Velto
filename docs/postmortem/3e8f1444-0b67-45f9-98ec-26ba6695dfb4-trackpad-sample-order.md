# Panning on both sides of a pinch loses the zoom

English | [中文](3e8f1444-0b67-45f9-98ec-26ba6695dfb4-trackpad-sample-order.zh.md)

Combining all pan deltas in one frame moved the last pan ahead of the pinch. The viewport also consumed only one operation. Preserve sample order and apply every operation at the pointer anchor. Compare floating-point deltas with tolerance.

[`zoom_bindings.rs`](../../ui/src/zoom_bindings.rs) · [`zoom.rs`](../../ui/src/zoom.rs) · [`tests.rs`](../../ui/src/zoom/tests.rs)

`macos_editor_mixed_motion_matches_three_frames_at_the_same_anchor` matched the final simulated viewport. Physical trackpad input remains unverified.
