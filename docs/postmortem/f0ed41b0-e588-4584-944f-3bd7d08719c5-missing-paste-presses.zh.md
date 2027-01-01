# 连续录制粘贴时丢失第一次按键

[English](f0ed41b0-e588-4584-944f-3bd7d08719c5-missing-paste-presses.md) | 中文

剪贴板没有文本时，`egui-winit` 可能只发送粘贴键的松开事件。Velto 的 `ClipboardKeys::translate` 只能记下一次缺失的按下事件，因此第二次松键会覆盖第一次待补的按下事件。现在，只要修饰键是在本窗口按下的，Velto 就会在原位置补齐每次缺失的按下事件。窗口失焦时清除手势状态。其他窗口的修饰键状态不能触发补键。

[`clipboard_keys.rs`](../../ui/src/actions/clipboard_keys.rs) · [`editor.rs`](../../ui/src/keyboard/editor.rs)

`macos_command_recording_uses_native_clipboard_strokes_without_pasting_text` 和 `macos_command_paste_recovers_only_a_local_missing_press` 使用合成事件通过。未访问系统剪贴板。
