# 端口 ID 改变后控制台可能被当成演奏输入

[English](d19545df-45c5-4671-ab32-45f545591bc0-console-port-identity.md) | 中文

## 触发条件与原因

控制台失联后保留原来的两个 ID。驱动为同名输入分配新 ID 时，桌面端可能恢复已保存的演奏路由，也可能把新端口识别为键盘。配对排除规则只检查 ID，自动发现则依据名称，控制消息因此可能进入轨道。

## 修复与检查

在[配对快照](../../protocol/src/midi_ports.rs)中保留确认时的输入名称，直到明确释放。[自动发现](../../ui/src/midi_ports/discovery.rs)跳过保留的 ID 和名称。[引擎](../../engine/src/session/midi_ports/mod.rs)刷新端口后重新核对名称。手动连接仍按确切 ID 处理。

[引擎检查](../../engine/src/session/midi_ports/console/tests.rs) `console_loss_blocks_automatic_input_with_the_same_name_and_a_new_id` 区分手动选择和自动恢复。[桌面端检查](../../ui/src/midi_ports/discovery/tests.rs) `console_reservation_blocks_saved_and_first_use_by_name_until_released` 覆盖两种自动接入路径。两项隔离检查均通过。静查确认两端都检查保留信息。尚未验证实物热插拔和驱动重命名。在[无窗端口选择测试](../../ui/src/devices/console/tests.rs)中，检查帧内容前应[清除未用的纹理更新](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)。清理后，两项端口选择检查和两项[检查器测试](../../ui/src/midi_chain/tests.rs)均通过。另见[停止录制时的控制台消息](90b0ebbc-6041-4158-9e87-e5b6102578ae-console-stop-drain.zh.md)。
