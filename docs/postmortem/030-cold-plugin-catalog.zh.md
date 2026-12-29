# 030 · 重启引擎后无法打开已保存的设备

[English](030-cold-plugin-catalog.md) | 中文

## 症状与复现

完整重启后工程仍有固定指纹的设备，首次双击却可能报 `Discover the pinned plugin processor first`，即使文件未移动。

## 原因与修复

`list_plugins` 读取内存目录。只有主动打开已停止实例才触发这条恢复路径。目录未建立时请求一次静态查找，等待完成后核对格式、类和指纹，宿主再次核验。加载工程时不得自动执行工厂扫描。

## 验证与边界

`explicit_open_rebuilds_a_cold_catalog_once_and_checks_the_pinned_class` 覆盖等待、匹配成功及类或指纹改变时拒绝。若静态信息和缓存中都没有该类，仍需主动扫描。未加载真实模块。

核对位置 · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

相关案例 · [027](027-desktop-plugin-confirmations.zh.md) · [031](031-editor-label-double-click.zh.md)
