# Recording drops the first of two paste strokes

English | [中文](f0ed41b0-e588-4584-944f-3bd7d08719c5-missing-paste-presses.zh.md)

When the clipboard has no text, `egui-winit` can send a paste key release without the press. Velto's `ClipboardKeys::translate` kept only one missing press, so a second release displaced the first pending press. It now restores every missing press at its original position if the modifier gesture began in the same window. Losing focus clears the gesture. A modifier snapshot from another window cannot trigger a press.

[`clipboard_keys.rs`](../../ui/src/actions/clipboard_keys.rs) · [`editor.rs`](../../ui/src/keyboard/editor.rs)

`macos_command_recording_uses_native_clipboard_strokes_without_pasting_text` and `macos_command_paste_recovers_only_a_local_missing_press` passed with synthetic events. No system clipboard was accessed.
