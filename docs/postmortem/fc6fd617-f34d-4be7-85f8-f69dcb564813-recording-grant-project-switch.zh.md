# 切换工程后录音授权消失

[English](fc6fd617-f34d-4be7-85f8-f69dcb564813-recording-grant-project-switch.md) | 中文

## 症状与根因

用引擎参数 `--allow-audio-recording` 授权的会话切换工程后仍能监听，却丢失录音权限。重新构建设备状态时只复制了输入权限。

## 修正

在 `6cdc120c` 中，[文件命令](../../engine/src/files.rs)在同一会话内切换工程时保留了两项权限，但没有复制已准备录音的轨道、采集流或待处理的录音。[启动流程](../../engine/src/main.rs)只将命令行参数指定的权限授予启动时的会话。另一个工程会话不会继承其中任何一项权限。对于已验证的桌面端，引擎会[在每次请求时检查额外权限](../../engine/src/session.rs)。

## 回归与边界

`explicit_device_grants_survive_a_project_switch_without_arming` 先检查仅允许输入的情况，再启用录音、切换工程并确认两项权限都保留。模拟后端未打开设备。在 `eb227762` 中，[设备测试](../../engine/src/session/devices/tests.rs)改用两个独立的工程包会话。`explicit_device_grants_stay_in_the_originating_session_without_arming` 检查原会话是否保留两项权限、另一会话是否无法启用输入，以及两个会话是否都没有开始录音。尚未测试驱动程序。
