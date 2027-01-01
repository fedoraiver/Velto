# 捏合前后都有平移时缩放丢失

[English](3e8f1444-0b67-45f9-98ec-26ba6695dfb4-trackpad-sample-order.md) | 中文

把一帧中的全部平移量合并会把最后一次平移提前到捏合之前，视口也只消费一个操作。现在按采样顺序在指针锚点逐项应用，并以容差比较浮点增量。

[`zoom_bindings.rs`](../../ui/src/zoom_bindings.rs) · [`zoom.rs`](../../ui/src/zoom.rs) · [`tests.rs`](../../ui/src/zoom/tests.rs)

`macos_editor_mixed_motion_matches_three_frames_at_the_same_anchor` 验证了模拟视口最终位置一致。未实测触控板。
