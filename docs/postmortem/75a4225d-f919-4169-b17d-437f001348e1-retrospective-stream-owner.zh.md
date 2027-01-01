# 排队的 MIDI 消息可能在原权限失效后才出队

[English](75a4225d-f919-4169-b17d-437f001348e1-retrospective-stream-owner.md) | 中文

## 触发条件与原因

驱动可能在打开输入口时就将音符放入队列。首次轮询前，原连接可能断开、被撤权或切换请求来源。如果等首包出队时才登记所属连接，重新授权后就可能找回旧输入。如果等打开端口后才记录流的起始时刻，也可能漏掉合法的首个音符。

## 修复

[端口管理器](../../engine/src/session/midi_ports/mod.rs)在打开输入口之前分配流编号并绑定直接调用方。打开失败时删除绑定。[私有缓冲](../../engine/src/session/retrospective.rs)核对实际端口和流、连接、请求来源以及经过验证的桌面身份。撤权或失联时删除绑定。恢复授权不会把旧数据交给新持有者。清空、禁用和切换工程时也会挡住重置前已到达的消息。

## 检查与限制

[内存回归](../../engine/src/session/retrospective/tests.rs) `retrospective_clear_disable_and_identity_changes_fence_pending_packets` 覆盖过期输入、禁用和来源变化。macOS 集成验证已通过此项以及被动设置与权限检查 `retrospective_private_commands_reject_delegation_and_persist_settings`。复核时 Windows 结果待验。静查确认在调用驱动前已绑定端口。[连接回归](../../engine/src/session/retrospective/ports.rs) `retrospective_unpolled_input_does_not_survive_revocation_or_connection_loss` 即使用测试驱动也需要系统租约，本次排除执行。尚未验证实物设备在端口打开期间送达消息的情况。

另见[找回前核对待处理队列](bdff8745-1209-43fb-b760-835de26438a5-retrospective-pending-input.zh.md)和[控制台如何保留输入名称](d19545df-45c5-4671-ab32-45f545591bc0-console-port-identity.zh.md)。
