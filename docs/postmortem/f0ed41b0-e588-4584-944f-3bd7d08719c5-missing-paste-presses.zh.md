# 连续录制粘贴时丢失第一次按键

[English](f0ed41b0-e588-4584-944f-3bd7d08719c5-missing-paste-presses.md) | 中文

剪贴板没有文本时，窗口适配器可能只发松开事件。单个待补事件槽会丢失第一次按键。现在按原位置补齐本窗口内的每次缺失按下事件，失焦就取消。其他窗口遗留的修饰键状态不能触发补键。

[`clipboard_keys.rs`](../../ui/src/actions/clipboard_keys.rs) · [`editor.rs`](../../ui/src/keyboard/editor.rs)

`macos_command_recording_uses_native_clipboard_strokes_without_pasting_text` 和 `macos_command_paste_recovers_only_a_local_missing_press` 使用合成事件通过。未访问系统剪贴板。
