# 027 · 桌面信任策略变化后插件操作仍重复确认

[English](027-desktop-plugin-confirmations.md) | 中文

## 症状与复现

用户把产品要求从逐次批准改为默认信任本机桌面操作。只判断 `client=gui` 会使普通连接有机会冒充桌面。

## 原因与修复

通过继承的私有通道，将每条连接的挑战值与界面子进程对应。只有经验证桌面直接发起的相应操作免确认。加载工程、导入绑定或普通脚本均不获权。自动保存状态和无障碍访问仍独立授权。

## 验证与边界

子进程连接、查找和编辑器权限用例用模拟身份通过。保留伪造标签和过期代次的反例。这里只验证 Velto 的判定路径。进程隔离不提供沙箱，也不能消除厂商许可框。

核对位置 · [plugin_host.rs](../../engine/src/session/plugin_host.rs) · `aadb366` · `f827710`

相关案例 · [025](025-instrument-fallback-after-crash.zh.md) · [030](030-cold-plugin-catalog.zh.md)
