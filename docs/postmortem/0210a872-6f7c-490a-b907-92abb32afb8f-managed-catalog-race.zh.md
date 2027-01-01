# 桌面首次连接时资源入口消失

[English](0210a872-6f7c-490a-b907-92abb32afb8f-managed-catalog-race.md) | 中文

## 症状与根因

桌面通过私有管道提交身份，立即从另一通道请求 `describe`。引擎此时仍可能返回受限目录，界面会在本次连接中一直沿用。

## 修正

[连接初始化](../../ui/src/remote.rs) 等待视图同步成功后再读取目录。如果客户端已收到质询，且首次同步返回 `denied`，最多重试同步五次，间隔 10 毫秒。不能重放写操作。

## 回归与边界

`delayed_identity_precedes_catalog_and_never_replays_a_write` 模拟身份迟到及响应丢失。未验证真实进程调度。
