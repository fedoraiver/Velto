# 捏合时指针下的曲线值发生偏移

[English](28699fc6-4f53-43b3-ad4e-5d01f241869e-curve-pinch-anchor.md) | 中文

各曲线轨有独立的内边距和滚动偏移，但垂直缩放采用了整个编辑器区域。现在使用指针下最近绘制的曲线轨区域。回归先核对拍位误差，再在新增节点的实际拍位采样。

[`canvas.rs`](../../ui/src/curves/canvas.rs) · [`navigation.rs`](../../ui/src/curves/tests/navigation.rs)

`macos_editor_curves_pinch_keeps_project_beats_and_one_edit_on_release` 模拟输入通过，并确认松开时只提交一次编辑。原生手势待验。

另见[捏合前后都有平移时缩放丢失](3e8f1444-0b67-45f9-98ec-26ba6695dfb4-trackpad-sample-order.zh.md)。
