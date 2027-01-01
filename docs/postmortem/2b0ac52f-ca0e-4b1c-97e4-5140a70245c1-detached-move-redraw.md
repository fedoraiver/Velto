# Detached Piano Roll still stalls without geometry commands

English | [中文](2b0ac52f-ca0e-4b1c-97e4-5140a70245c1-detached-move-redraw.zh.md)

## Symptoms and reproduction

A second report arrived after the geometry fix. In that version, tracing `Moved` through egui-winit and immediate viewports helped distinguish repaint work from changes to saved coordinates.

## Cause and fix

A child repaint could relayout the whole studio on each move. Coalesce pure moves on Windows only when another refresh is already scheduled. Keep input, DPI changes, lifecycle events, the last normal frame and a refresh source when the main window is hidden.

## Checks and limits

An isolated Win32 probe issued 120 moves. With a refresh pending, extra repaint requests fell from 120 to 0. The final position stayed the same. `piano_moves_share_the_main_repaint_and_keep_the_last_normal_frame` passed. The probe modeled forwarding to the parent. It measured neither frame rate nor continuous dragging of a live Velto window. In `03a7211`, detached panels moved inside the studio viewport. The current test `title_drag_and_corner_resize_survive_hide_and_explicit_layout_restore` checks layout restoration there.

Source · [tests.rs](../../ui/src/detached/tests.rs) · `ab4dd5c`

Related cases · [Dragging a detached panel sends moves back to Windows](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.md) · [Dense Arrangement scrolling generates excessive geometry](9b2ddbbc-2661-457a-adb7-b4a1e106752b-dense-clip-thumbnails.md)
