# 048 · 切换共享监听时意外提示忙碌

[English](048-shared-monitor-ownership.md) | 中文

## 症状与根因

即便会话只共享监听，桌面也拥有录音控件。按桌面的有效权限判断独占性，导致引擎把共享监听当成独占录音。

## 修正

[设备命令](../../engine/src/session/devices.rs)按会话授权计算 `monitoring_shared`。第二个连接可切换同轨监听，但不会取得录音权限。录音仍归准备输入的连接。

## 回归与边界

`input_only_monitoring_is_shared_in_both_directions_without_transferring_ownership` 覆盖两种准备顺序。另查 `recording_grant_keeps_monitoring_exclusive_to_the_arming_connection`。两者都使用模拟设备提供器。
