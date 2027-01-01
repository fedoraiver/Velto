# 更改 MIDI 路由时可能保留失效的输出

[English](0a347fd9-cdc7-4438-ae8f-09279c4cda27-midi-reroute-release.md) | 中文

## 现象与复现

按住一个发往输出端口 A 的音符。在输入路由中保留 A 并添加输出端口 B。如果向 A 发送松键消息失败，引擎仍可能重新打开输入端口，将消息发往已经关闭的输出端口。

## 根因与修复

引擎先[验证路由](../../engine/src/session/midi_ports/mod.rs)，再关闭旧输入端口。释放音符时，发送失败可能导致已经通过验证的输出端口关闭。现在引擎会在清理完成后、打开新事件流前，重新检查请求中的每个 MIDI 输出端口。如果所需的输出端口已经关闭，`connect_midi_port` 会返回 `invalid`，输入端口保持断开。请先重新连接该输出端口，或在重新连接输入端口时将它从路由中移除。

## 验证与限制

修复前，回复中缺少预期的 `invalid` 错误码。[内存回归测试](../../engine/src/session/midi_ports/tests/timing.rs) `rerouting_rechecks_outputs_after_a_failed_release` 已在 Windows 上通过。它检查 A 和输入端口是否都保持关闭，以及重新连接输入端口并只选 B 后能否转发下一个音符。实际硬件上的恢复行为尚未验证。

[多路 MIDI 输入的事件排序](704aa409-7359-4e9f-b06c-40f6a9684991-midi-input-merge.zh.md)说明了路由保持连接时多个输入端口如何共同保持同一音符。
