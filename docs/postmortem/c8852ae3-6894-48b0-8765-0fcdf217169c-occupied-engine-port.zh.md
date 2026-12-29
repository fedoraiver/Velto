# 关闭界面后端口仍被占用

[English](c8852ae3-6894-48b0-8765-0fcdf217169c-occupied-engine-port.md) | 中文

## 症状与复现

桌面消失后 `status` 仍有响应，再启动只得到笼统错误。先识别监听者，保留现有文件和运行进程。

## 原因与修复

引擎和窗口的生命周期分离。限时探测本机端口。即使构建相同，也要通过私有通道核对进程、映像、工程、设置和启动权限，才可重开。拒绝旧版和其他服务。

## 验证与边界

端口模拟覆盖无响应、其他服务和版本失配。用 `tools/launcher_session_tests.py` 关闭替身窗口，检查匹配的重开保留引擎 PID。工程或权限不同必须失败。替身不覆盖真实窗口。

核对位置 · [Velto-Session.ps1](../../tools/Velto-Session.ps1) · `8d55a91` · `040e50b`

相关案例 · [构建成功后仍看不到新控件](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.zh.md)
