# 后台工作期间，复用同一会话却判为不同

[English](02d0373d-d02a-4b85-b327-bde367403ba6-session-reuse-activity.md) | 中文

## 症状与根因

`open_session` 和 `list_sessions` 会返回实时的 `active` 与 `idle` 标志。测试逐项比较了两次请求返回的字段。尽管会话 ID、工程、端口、进程和构建都相同，测试仍然失败了。

## 修正

在 `tools/managed_session_tests.py` 中比较稳定的身份字段。在需要依据活动状态作出决定时再断言相应行为，例如仍有客户端绑定时拒绝关闭。见 `ac8c6d4`。

## 回归与边界

`test_managed_sessions` 使用两个临时工程和各自独立的 CLI、MCP 绑定，验证通过。该测试不要求后台任务遵循特定的调度时序。
