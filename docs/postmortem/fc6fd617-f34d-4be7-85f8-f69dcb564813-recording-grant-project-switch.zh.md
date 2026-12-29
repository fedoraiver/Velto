# 切换工程后录音授权消失

[English](fc6fd617-f34d-4be7-85f8-f69dcb564813-recording-grant-project-switch.md) | 中文

## 症状与根因

用引擎参数 `--allow-audio-recording` 授权的会话切换工程后仍能监听，却丢失录音权限。重新构建设备状态时只复制了输入权限。

## 修正

[切换工程](../../engine/src/files.rs)时保留两项会话权限。不要复制已准备音轨、输入流或录制中的片段。引擎启动的桌面按请求获得额外权限。

## 回归与边界

`explicit_device_grants_survive_a_project_switch_without_arming` 先检查仅允许输入，再启用录音、切换工程并检查两项权限均保留。模拟后端未打开设备，未测驱动。
