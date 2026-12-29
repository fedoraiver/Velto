# 004 · Dragging a detached panel sends moves back to Windows

English | [中文](004-detached-geometry-echo.zh.md)

## Symptoms and reproduction

Dragging or resizing a floating panel could cause jitter. Trace the commands sent during movement, including the difference between outer position and client size.

## Cause and fix

Feeding observed window geometry into the builder every frame turned observations into fresh positioning requests. Set initial bounds on creation or explicit restoration. Keep current measurements in memory, persist stable values after 200 ms and include the latest valid frame on explicit save.

## Checks and limits

`native_drag_and_resize_never_echo_geometry_back_to_the_window_manager` passed with synthetic window events. Check that no outer-position or inner-size command echoes during a drag. Removing the feedback did not eliminate the separate redraw cost.

Source · [detached.rs](../../ui/src/detached.rs) · `8159808`

Related cases · [005](005-detached-move-redraw.md) · [006](006-unreachable-title-bar.md) · [008](008-tab-insertion-index.md)
