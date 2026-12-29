# 050 · 迟到的 I/O 通知导致配置未变的 VST2 实例退出

[English](050-delayed-vst2-io-change.md) | 中文

## 症状与根因

插件在初始化时发出的延迟变更通知可能稍后才到达。每次通知都无条件设置失效标志，会让已验证的布局失效。

## 修正

[宿主回调](../../engine/src/plugins/host/vst2/callback.rs)比对实际配置和已批准配置。数值相同时允许重复通知。一旦确实发生变化，不能自动重新启用原配置。

## 回归与边界

`vst2_repeated_io_notifications_only_retire_changed_configurations` 模拟重复通知与真实配置变化，未运行厂商的窗口消息循环。
