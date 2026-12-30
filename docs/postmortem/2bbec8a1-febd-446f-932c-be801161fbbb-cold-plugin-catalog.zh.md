# 重启引擎后无法打开已保存的设备

[English](2bbec8a1-febd-446f-932c-be801161fbbb-cold-plugin-catalog.md) | 中文

## 症状与复现

完整重启后工程仍有固定指纹的设备，首次双击却可能报 `Discover the pinned plugin processor first`，即使文件未移动。

## 原因与修复

`list_plugins` 读取内存目录。现在桌面端会在[连接时恢复插件列表](b78bd19c-754f-41e4-9499-6230382ba15a-scan-cache-role.zh.md)。若列表仍未建立，主动打开已停止的实例仍可触发恢复。目录未建立时请求一次静态查找，等待完成后核对格式、类和指纹，宿主再次核验。加载工程时不得自动执行工厂扫描。

## 验证与边界

`explicit_open_rebuilds_a_cold_catalog_once_and_checks_the_pinned_class` 覆盖等待、匹配成功及类或指纹改变时拒绝。若静态信息和缓存中都没有该类，仍需主动扫描。未加载真实模块。

核对位置 · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

相关案例 · [桌面信任策略变化后插件操作仍重复确认](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.zh.md) · [双击设备名称没有打开编辑器](9773a49b-f7ac-48ab-a5a4-5c498ab2f0b3-editor-label-double-click.zh.md)
