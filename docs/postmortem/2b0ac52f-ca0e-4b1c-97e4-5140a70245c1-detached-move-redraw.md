# Detached Piano Roll still stalls without geometry commands

English | [中文](2b0ac52f-ca0e-4b1c-97e4-5140a70245c1-detached-move-redraw.zh.md)

## Symptoms and reproduction

A second report arrived after the geometry fix. Trace `Moved` through egui-winit and immediate viewports before revisiting saved coordinates.

## Cause and fix

A child repaint could relayout the whole studio on each move. Coalesce pure moves on Windows only when another refresh is already scheduled. Keep input, DPI changes, lifecycle events, the last normal frame and a refresh source when the main window is hidden.

## Checks and limits

An isolated Win32 probe issued 120 moves. Extra repaint requests fell from 120 to 0 with a pending refresh, with the same final position. `piano_moves_share_the_main_repaint_and_keep_the_last_normal_frame` passed. The probe modeled forwarding to the parent. It measured neither frame rate nor continuous dragging of a live Velto window.

Source · [tests.rs](../../ui/src/detached/tests.rs) · `ab4dd5c`

Related cases · [Dragging a detached panel sends moves back to Windows](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.md) · [Dense Arrangement scrolling generates excessive geometry](9b2ddbbc-2661-457a-adb7-b4a1e106752b-dense-clip-thumbnails.md)
