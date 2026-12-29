# 062 · 桌面首次连接时资源入口消失

[English](062-managed-catalog-race.md) | 中文

## 症状与根因

桌面通过私有管道提交身份，立即从另一通道请求 `describe`。引擎此时仍可能返回受限目录，界面会在本次连接中一直沿用。

## 修正

[连接初始化](../../ui/src/remote.rs) 等待首次视图同步成功，再读取目录。只在已收到挑战且身份待确认时有限重试初始同步。写操作不能重放。

## 回归与边界

`delayed_identity_precedes_catalog_and_never_replays_a_write` 模拟身份迟到及响应丢失。未验证真实进程调度。
