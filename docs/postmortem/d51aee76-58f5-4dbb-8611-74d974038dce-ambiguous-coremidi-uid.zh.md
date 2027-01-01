# 读不到端口名导致重复 MIDI 标识漏判

[English](d51aee76-58f5-4dbb-8611-74d974038dce-ambiguous-coremidi-uid.md) | 中文

同向两个端口具有相同 UID 时，先丢弃读不到名称的端口，会让另一个看起来唯一。现在先收集所有可读的非零 UID，排除歧义后才展示有名称且在线的端口。重连执行同样的检查，不按名称改接。

[`backend.rs`](../../engine/src/session/midi_ports/backend.rs) · [`coremidi.rs`](../../engine/src/session/midi_ports/backend/coremidi.rs)

`coremidi_unreadable_name_still_makes_the_uid_ambiguous` 使用合成端口通过。硬件重连待验。
