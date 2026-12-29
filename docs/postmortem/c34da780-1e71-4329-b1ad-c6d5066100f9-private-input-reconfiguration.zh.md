# 远程修改设备配置可能丢弃桌面私有录音

[English](c34da780-1e71-4329-b1ad-c6d5066100f9-private-input-reconfiguration.md) | 中文

## 症状与根因

重新配置会关闭设备流。没有输入权限的客户端既能借此解除桌面的准备状态，也能直接请求解除。旧的紧急解除逻辑假设所有输入都已共享。

## 修正

私有输入处于活动状态时，[输入权限检查](../../engine/src/session/devices.rs)同时保护这两个入口。保留断连和故障时的内部安全关闭。没有改变设置的请求不能中断录音。

## 回归与边界

`private_desktop_input_rejects_remote_disarm_and_reconfiguration` 模拟准备输入后检查远程操作。该用例不采集声音，也不验证实体设备。
