# A pinch moves the curve value beneath the pointer

English | [中文](28699fc6-4f53-43b3-ad4e-5d01f241869e-curve-pinch-anchor.zh.md)

The editor used its entire body as the vertical zoom reference even though individual lanes have their own insets and scroll offsets. Use the last painted lane under the pointer. The regression now samples the inserted knot at its actual beat after checking the beat tolerance.

[`canvas.rs`](../../ui/src/curves/canvas.rs) · [`navigation.rs`](../../ui/src/curves/tests/navigation.rs)

`macos_editor_curves_pinch_keeps_project_beats_and_one_edit_on_release` passed with simulated input, including a single edit on release. Native gestures remain unverified.

See also [Panning on both sides of a pinch loses the zoom](3e8f1444-0b67-45f9-98ec-26ba6695dfb4-trackpad-sample-order.md).
