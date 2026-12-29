# 045 · VST2 首个音符让正常工作的宿主退出

[English](045-vst2-event-zero-return.md) | 中文

## 症状与根因

MIDI 分发器处理完事件后可能返回零。要求返回值必须为正会把成功送达误判为整个进程组故障。

## 修正

[事件打包器](../../engine/src/plugins/host/vst2/midi.rs)检查事件范围，只投递一次，并忽略各实现含义不同的返回值。工作进程仍校验配置。收到零值时不要重发。

## 回归与边界

`vst2_zero_return_after_event_delivery_keeps_the_group_alive` 使用模拟分发器，检查第 16 通道、相对偏移、重置时仅一次释放及无效 ID 拒绝。仅覆盖事件数据。
