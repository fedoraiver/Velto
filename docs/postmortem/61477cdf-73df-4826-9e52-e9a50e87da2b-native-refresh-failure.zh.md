# 两次请求之间的原生编辑器定位失败没有反馈

[English](61477cdf-73df-4826-9e52-e9a50e87da2b-native-refresh-failure.md) | 中文

## 症状与复现

原生编辑器成功内嵌后，让它的窗口或所属窗口在两次请求之间消失。编辑器可能已经恢复为独立窗口，Wrapper 却仍认为内嵌定位有效。要检查不同实例的错误是否相互独立，可在下一次回复前移动另一个编辑器。

## 原因与修复

[工作进程的消息循环](../../engine/src/plugins/host/worker/rack.rs)丢弃了[定位刷新](../../engine/src/plugins/host/worker/placement.rs)返回的错误。[IPC 回复处理逻辑](../../engine/src/plugins/host/ipc.rs)只接受尚在等待定位回复的实例索引。已内嵌的窗口即使没有新的定位请求，也可能失去显示区域。

`432a6cc` 让工作进程按实例记录失败标记，并在空闲轮询之间保留。新定位只更新对应实例的结果，下一次回复将这些标记上报一次并清空。[宿主的定位槽位](../../engine/src/plugins/host/placement.rs)要求索引严格递增，且对应实例仍绑定显示区域或正在执行定位操作。失败时解除绑定，其他回复不会清除错误。常规定位成功后清除错误。当编辑器不再满足已获批准且已打开的条件时，重置槽位也会清除错误。

[编辑器状态](../../engine/src/session/plugin_editor.rs)通过 `placement_error` 报告错误。`67cdf4f` 中的 [Wrapper 状态处理](../../ui/src/wrapper.rs)在定位结束后检查结果，失败时清除确认标记，将内嵌视图切换为独立窗口并显示警告。

## 校验与边界

- [模拟工作进程](../../engine/src/plugins/host/ipc/tests.rs) · `pump_fallback_survives_idle_ticks_and_unrelated_placements` 模拟显示区域丢失，经过两轮消息处理后检查失败只上报一次。两个实例都失败时，恢复其中一个仍保留另一个的报告。
- [槽位模拟用例](../../engine/src/plugins/host/placement.rs) · `refresh_failure_is_scoped_to_an_owned_surface_and_latched_until_recovery` 检查无效索引被拒绝、错误持续保留以及恢复后清除。

静态核对已追踪错误传递到 Wrapper 的路径。本次记录未运行这些模拟用例。它们无法验证 Windows 实机上的窗口归属变化、原生窗口恢复或真实插件丢失窗口后的行为。

相关问题 · [原生编辑器无法跟随 Wrapper 独立缩放](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.zh.md)
