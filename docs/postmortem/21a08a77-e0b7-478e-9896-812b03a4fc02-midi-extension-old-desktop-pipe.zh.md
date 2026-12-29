# 首个键盘事件导致旧版桌面连接失效

[English](21a08a77-e0b7-478e-9896-812b03a4fc02-midi-extension-old-desktop-pipe.md) | 中文

## 症状与根因

两个版本都会发连接质询。立即发送 `MidiConnected` 会让旧版读取端因无法识别消息而关闭共用控制管道，主窗口的身份也随之失效。

## 修正

[键盘输出](../../ui/src/keyboard/output.rs)先用自己的连接查询 `status`。只有 `desktop_midi: false` 才发送身份消息。等待管道更新时仅轮询只读状态，不能重发音符或录音请求。

## 回归与边界

`desktop_midi_probes_before_writing_a_new_pipe_frame` 模拟字段缺失、字段类型错误、已确认和延迟握手。无需运行旧程序或连接 MIDI 端口。

## 取消兼容性预探后的更正

`59ead2c` 删除了针对旧版引擎的预探。收到质询后，[键盘输出](../../ui/src/keyboard/output.rs)先通过私有管道发送 [`MidiConnected`](../../ui/src/plugins/editor_keys.rs)。写入失败就跳过状态查询。写入成功后，在键盘自己的连接上查询只读的 `status`，若 `desktop_midi` 为 `false`，则在 50 毫秒内继续轮询。身份确认期间绝不重发音符或录音命令。

替代用例 `desktop_midi_checks_status_only_after_sending_the_challenge` 模拟发送失败，以及发送成功后状态先返回 `false` 再返回 `true` 的情况。它检查操作顺序，不验证旧版引擎兼容性。
