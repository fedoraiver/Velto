# VST2 首个音符让正常工作的宿主退出

[English](26a9f469-3dc5-4114-85e4-1df5faee00e1-vst2-event-zero-return.md) | 中文

## 症状与根因

MIDI 分发器处理完事件后可能返回零。要求返回值必须为正会把成功送达误判为整个进程组故障。

## 修正

工作进程检查事件数量、偏移、通道、键值和力度。[VST2 事件打包器](../../engine/src/plugins/host/vst2/midi.rs)检查音符 ID，只投递一次并忽略语义不一致的返回值。返回零时不能重发。

## 回归与边界

`vst2_zero_return_after_event_delivery_keeps_the_group_alive` 使用模拟分发器，检查第 16 通道、相对偏移、重置时仅一次释放及无效 ID 拒绝。仅覆盖事件数据。
