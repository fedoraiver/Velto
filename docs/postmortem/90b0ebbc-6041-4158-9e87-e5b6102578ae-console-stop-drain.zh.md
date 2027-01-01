# 停止 MIDI 录制时可能在排空队列的过程中执行控制台编辑

[English](90b0ebbc-6041-4158-9e87-e5b6102578ae-console-stop-drain.md) | 中文

## 触发条件与原因

另一个端口的控制台按键消息可能早于最后一条演奏消息。已断开的录制流也可能引用现在由控制台使用的端口 ID。排空错误的消息会在 Stop 内执行 `SetTrack`。[安装编辑结果](../../engine/src/session.rs)会清空录制状态，此时无条件取出原录制就可能触发 panic。仅凭端口 ID 无法确定原来的流。

## 修复与检查

[共享合并入口](../../engine/src/session/midi_ports/mod.rs)保留到达截止时刻、流检查、各输入的先进先出顺序和有界预算。Stop 排除控制台输入和反馈，由之后的常规轮询处理这些消息。[Stop](../../engine/src/session/recording.rs) 排空后重新核对录制、当前权限、修订号、工程和流。录制缺失或失效时不能提交替代录制。受管会话中的[延迟访问](../../engine/src/session/participants/local.rs)要求原桌面端的授权仍然有效。

[队列检查](../../engine/src/session/midi_ports/console/tests.rs) `console_stop_merge_defers_an_earlier_switch_and_rejects_a_reused_id` 核对事件游标、保留的按键消息和独立撤销步骤。隔离队列检查通过。检查源码确认 Stop 合并期间不会分派控制台操作。[完整录制回归](../../engine/src/session/midi_ports/tests.rs) `console_does_not_reenter_recording_stop_on_the_same_or_a_different_input` 覆盖两种端口角色。本次审查未运行该用例。未操作设备或启动录制。另见[排队消息的选轨边界](6ad4d2eb-7595-4198-bc8f-c6a9db094e8e-midi-queued-selection.zh.md)和[按输入名称重连](d19545df-45c5-4671-ab32-45f545591bc0-console-port-identity.zh.md)。
