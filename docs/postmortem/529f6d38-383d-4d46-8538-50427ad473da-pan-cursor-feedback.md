# The move cursor flashes only when a canvas pan ends

English | [中文](529f6d38-383d-4d46-8538-50427ad473da-pan-cursor-feedback.zh.md)

## Symptoms and cause

With Velto cursors enabled, hold the middle button over empty canvas space and drag to a scroll limit. The hollow arrow changed to the system arrow. The four-way move cursor appeared briefly on release before the hollow arrow returned.

[Navigation](../../ui/src/zoom.rs) owned the press through release to apply the final movement. [The controls](../../ui/src/zoom/controls.rs) requested move throughout that interval. [The cursor resolver](../../ui/src/cursor.rs) consumed the request and cleared the image on every frame with the middle button down. Only the release frame escaped that check.

## Fix

Report a held pan separately for each viewport using the button captured from the [effective gesture](../../ui/src/zoom_bindings.rs). Keep the move image and the system grabbing fallback while the capture is valid, even when the view stops moving. A cancelled pan retains its button until release so ordinary hover can resume without starting a new drag. Other middle presses keep their previous handling. On release, apply the final movement before checking the scrollbar under the pointer.

## Checks and limits

Static inspection covered capture, cancellation and final cursor output. Targeted Rust formatting, whitespace and bilingual document checks passed. The following four [headless tests](../../ui/src/cursor/tests/pan.rs) passed on macOS. A separate clip drag check now distinguishes a valid track from empty space below the last track. The corrected check passed on macOS. Native cursor composition and physical mouse input remain unverified.

- `captured_pan_keeps_move_at_limits_and_restores_hover_on_release` checks the main viewport image and the detached viewport's painted texture.
- `cancelled_pan_yields_immediately_and_cannot_restart_while_held` covers a changed view, focus loss and pointer exit.
- `pan_follows_the_bound_button_and_keeps_native_fallback` covers cleared and rebound gestures with themed cursors on and off.
- `pan_release_uses_the_scrollbar_grip_under_the_final_view` checks the grip on the release frame.

See also [system cursors over empty editor space](1f2f06d1-13ff-4d32-b853-de720fcfdcc9-cursor-client-gaps.md) and [cursor feedback during divider drags](f6e1a262-a237-4a9d-9186-67227208bd21-native-resize-cursor.md).
