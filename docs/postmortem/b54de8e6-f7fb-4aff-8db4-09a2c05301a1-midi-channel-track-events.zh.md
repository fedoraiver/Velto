# MIDI 通道变更可能漏发轨道事件

[English](b54de8e6-f7fb-4aff-8db4-09a2c05301a1-midi-channel-track-events.md) | 中文

## 触发条件和原因

只替换轨道中的 `midi_channel` 就能改变[导出 MIDI](../../engine/src/midi/export.rs) 时音符所用的通道。[会话](../../engine/src/session.rs)载入新修订并报告了项目变更，但[轨道比较](../../engine/src/automation/events/diff.rs)遗漏了这个字段，轨道订阅者收不到这次变更。[轨道查询](../../engine/src/automation/context.rs)也遗漏了该字段，明确指定它时会报错。

## 修复

检测轨道变更时比较可选的通道值。每条轨道查询结果都包含 `midi_channel`，取值为 1 到 16，自动分配时为 `null`。

## 验证和边界

静态检查从[解析器](../../engine/src/format.rs)追踪了这个独立字段在事件和查询中的处理。[元数据回归测试](../../engine/src/automation/context.rs) `track_queries_and_events_follow_midi_channel_only_edits` 覆盖设置、更改和清除通道。每次编辑后，选取字段应得到预期值，事件只应报告受影响的轨道。在 Apple 芯片上，`c00a5762` 的这项测试通过。尚未验证实时订阅和 MIDI 文件导出。
