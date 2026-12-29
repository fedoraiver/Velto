# 043 · 切换工程后录音授权消失

[English](043-recording-grant-project-switch.md) | 中文

## 症状与根因

新建工程后仍能监听，但启动时已用 `--allow-audio-recording` 获权的客户端不能再录音。切换工程时重新构造了设备状态，只复制了输入权限。

## 修正

[切换工程](../../engine/src/files.rs)时保留两项会话权限。不要复制已准备音轨、输入流或录制中的片段。引擎启动的桌面按请求获得额外权限。

## 回归与边界

`explicit_device_grants_survive_a_project_switch_without_arming` 对比 `new_project` 前后的两项权限，断言设备打开次数为零。模拟后端测试已通过，未验证驱动行为。
