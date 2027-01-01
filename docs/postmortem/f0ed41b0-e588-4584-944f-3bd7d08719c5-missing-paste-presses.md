# Recording drops the first of two paste strokes

English | [中文](f0ed41b0-e588-4584-944f-3bd7d08719c5-missing-paste-presses.zh.md)

The window adapter can emit releases without presses when the clipboard lacks text. One pending slot lost the first missing stroke. Restore all local missing presses at their original positions and cancel on focus loss. Never turn a foreign modifier snapshot into a press.

[`clipboard_keys.rs`](../../ui/src/actions/clipboard_keys.rs) · [`editor.rs`](../../ui/src/keyboard/editor.rs)

`macos_command_recording_uses_native_clipboard_strokes_without_pasting_text` and `macos_command_paste_recovers_only_a_local_missing_press` passed with synthetic events. No system clipboard was accessed.
