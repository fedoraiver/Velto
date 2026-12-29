# 首个键盘事件导致旧版桌面连接失效

[English](21a08a77-e0b7-478e-9896-812b03a4fc02-midi-extension-old-desktop-pipe.md) | 中文

## 症状与根因

两个版本都会发连接质询。立即发送 `MidiConnected` 会让旧版读取端因无法识别消息而关闭共用控制管道，主窗口的身份也随之失效。

## 修正

[键盘输出](../../ui/src/keyboard/output.rs)先用自己的连接查询 `status`。只有 `desktop_midi: false` 才发送身份消息。等待管道更新时仅轮询只读状态，不能重发音符或录音请求。

## 回归与边界

`desktop_midi_probes_before_writing_a_new_pipe_frame` 模拟字段缺失、字段类型错误、已确认和延迟握手。无需运行旧程序或连接 MIDI 端口。
