# The mixer fader or a dock divider shows Windows resize arrows

English | [中文](f6e1a262-a237-4a9d-9186-67227208bd21-native-resize-cursor.zh.md)

## Symptoms and reproduction

Hover over a channel gain handle, then drag past its bounds. Repeat at the split above Piano Roll and on a lane divider. Drag the vertical divider between Browser and Arrangement across the canvas. Compare the cursor during capture, after release, and while editing text.

## Cause and fix

The controls requested native resize icons, which the cursor finalizer deliberately preserves. Register a semantic request for the active axis before finalization. Give vertical movement the velocity glyph and horizontal adjustment the stretch glyph. Track the edit lifetime as well as pointer capture so cancellation cannot leak a drag cursor. Leave text entry, IME, the native frame and the opt-out path alone.

The vertical split in [layout.rs](../../ui/src/layout.rs) still requested a Windows horizontal resize cursor. Its old test even required a missing themed image. Route this split through the same stretch request as other width adjustments. Keep the pointer during capture and release it on cancellation or focus loss.

## Checks and limits

Synthetic divider checks passed for clipping, focus, release and cancellation. Test both axes with `vertical_dock_divider_keeps_stretch_over_canvas_until_release` and `dock_dividers_stop_resizing_on_escape_or_focus_loss`. Check controls with `music_controls_keep_their_axis_cursor_and_commit_only_on_release`. Native Windows cursor transitions and device interaction remain untested.

Source · [cursor.rs](../../ui/src/cursor.rs) · [edit.rs](../../ui/src/music_controls/edit.rs) · `1f152b9` · `dccda39`

Related cases · [System arrow or I-beam leaks into editor space](1f2f06d1-13ff-4d32-b853-de720fcfdcc9-cursor-client-gaps.md)
