# 读不到端口名导致重复 MIDI 标识漏判

[English](d51aee76-58f5-4dbb-8611-74d974038dce-ambiguous-coremidi-uid.md) | 中文

同一方向的两个端口共用一个 UID 时，忽略名称无法读取的端口，会让另一个端口看起来独占该 UID。现在先收集所有可读的非零 UID，排除歧义后才展示有名称且在线的端口。重连执行同样的检查，不按名称改接。

[`backend.rs`](../../engine/src/session/midi_ports/backend.rs) · [`coremidi.rs`](../../engine/src/session/midi_ports/backend/coremidi.rs)

`coremidi_unreadable_name_still_makes_the_uid_ambiguous` 使用合成端口通过。硬件重连待验。
