# 重启引擎后无法打开已保存的设备

[English](2bbec8a1-febd-446f-932c-be801161fbbb-cold-plugin-catalog.md) | 中文

## 症状与复现

完整重启后工程仍有固定指纹的设备，首次双击却可能报 `Discover the pinned plugin processor first`，即使文件未移动。

## 原因与修复

`list_plugins` 读取内存目录。现在桌面端会在[连接时恢复插件列表](b78bd19c-754f-41e4-9499-6230382ba15a-scan-cache-role.zh.md)。用户主动打开已停止的实例时也能触发恢复。Windows x64 上两条路径共用带版本号的[启动请求](../plugin-discovery.zh.md)。等待列表恢复后核对格式、类和指纹。若列表中没有绑定的设备，请用户手动刷新。宿主会再次核验。加载工程时不得自动执行工厂扫描。

## 验证与边界

`explicit_open_rebuilds_a_cold_catalog_once_and_checks_the_pinned_class` 覆盖等待、匹配成功及类或指纹改变时拒绝。若静态信息和缓存中都没有该类，仍需主动扫描。未加载真实模块。

核对位置 · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

相关案例 · [桌面信任策略变化后插件操作仍重复确认](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.zh.md) · [双击设备名称没有打开编辑器](9773a49b-f7ac-48ab-a5a4-5c498ab2f0b3-editor-label-double-click.zh.md)

## 目录刷新或其他启动请求抢先完成

打开已保存的实例，让目录返回与工程固定信息完全匹配的条目。在桌面端发送 `control_plugin_host` 之前，开始刷新目录，或从别处完成同一实例的启动。前一种情况下，[宿主查找逻辑](../../engine/src/plugins/host/mod.rs)在刷新期间无法使用目录。后一种情况下，该实例已有工作进程。[会话](../../engine/src/session/plugin_host.rs)过去会把两种情况都报为 `denied`。刚放置的设备每次点**重试**也都会跳过目录检查，目录清空后就可能不断遭遇同样的拒绝。

现在会话在请求授权或预留工作进程前将这些冲突报为 `busy`。[启动队列](../../ui/src/plugin_launch.rs)重新查询宿主，核实已运行实例的身份后再打开编辑器。如果刚放置的设备仍需启动，队列会在原有时限内等待目录刷新并核对固定信息。用户主动[重试](../../ui/src/plugin_launch/loading.rs)时，可以像手动打开一样恢复空目录。目录查询遭拒后，本次尝试结束。如果对应模块有错误，且没有与固定信息完全匹配的可用副本，就显示该模块的错误。启动被拒、指纹变更或出现[故障代次](e9b11688-dee3-480d-b751-c4c21a8f241e-worker-failure-cause.zh.md)都不会授权自动重启。

静态核对比较了改动前后的查找条件和应答分支。定向 Rust 格式、语法、界面路径及空白检查均通过。会话检查 `launch_contention_is_busy_before_requesting_approval` 和[桌面应答夹具](../../ui/src/plugin_launch/tests/recovery.rs)覆盖并发冲突、拒绝、重试及固定信息变更，使用模拟应答在 macOS 上验证通过。未打开真实工程，未启动查找任务、工作进程或插件，尚未核实特定安装环境中的失败原因。
