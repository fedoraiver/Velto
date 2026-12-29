# Dragging a detached panel sends moves back to Windows

English | [中文](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.zh.md)

## Symptoms and reproduction

Dragging or resizing a floating panel could cause jitter. Trace the commands sent during movement, including the difference between outer position and client size.

## Cause and fix

Feeding observed window geometry into the builder every frame turned observations into fresh positioning requests. Set initial bounds on creation or explicit restoration. Keep current measurements in memory, persist stable values after 200 ms and include the latest valid frame on explicit save.

## Checks and limits

`native_drag_and_resize_never_echo_geometry_back_to_the_window_manager` passed with synthetic window events. Check that no outer-position or inner-size command echoes during a drag. Removing the feedback did not eliminate the separate redraw cost.

Source · [detached.rs](../../ui/src/detached.rs) · `8159808`

Related cases · [Detached Piano Roll still stalls without geometry commands](2b0ac52f-ca0e-4b1c-97e4-5140a70245c1-detached-move-redraw.md) · [A restored window has no reachable title bar](dfde5d57-9bdc-4450-9a42-403000873c88-unreachable-title-bar.md) · [Steps cannot be dropped before Mixer](09150808-cbe5-489b-9336-c74efafe7155-tab-insertion-index.md)
