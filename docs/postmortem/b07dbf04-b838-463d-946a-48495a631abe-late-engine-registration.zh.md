# 启动迟到导致未登记的引擎仍占工程锁

[English](b07dbf04-b838-463d-946a-48495a631abe-late-engine-registration.md) | 中文

## 症状与根因

等待就绪超时后只丢弃进程句柄，子进程仍会运行。迟到的回复可能使持有写锁的引擎无法被发现。

## 修正

[移交进程管理权](../../manager/src/manager/engine.rs)前核对就绪消息。失败时检查刚创建的子进程句柄后限时清理。已登记的引擎不适用此操作。

## 回归与边界

`timeout_cancels_pending_startup_before_a_late_reply` 与 `queued_ready_reply_transfers_ownership_even_at_the_deadline` 使用模拟消息。未中断用户进程。
