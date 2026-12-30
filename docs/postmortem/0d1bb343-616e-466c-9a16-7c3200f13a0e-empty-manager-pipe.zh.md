# 列出会话时报文件意外结束

[English](0d1bb343-616e-466c-9a16-7c3200f13a0e-empty-manager-pipe.md) | 中文

## 症状与根因

`list_sessions` 在尚未打开工程时就返回 `manager_io`。即使管理器已监听，客户端也在读到首条消息前失败。Windows 字节管道使用 `PIPE_NOWAIT` 时，对端准备消息期间，仍连接的管道可能成功返回零字节。

## 修正

在 [pipe.rs](../../manager/src/manager/pipe.rs) 中，读取零字节后调用 `PeekNamedPipe`，保留已排队的字节。管道仍连接且为空时，在原期限内等待。管道断开时传递错误。保留对端、构建和消息检查，每个请求只发送一次。

## 回归与边界

独立 Windows 管道探针在修复前报 `UnexpectedEof`，修复后完成问候、请求、响应和确认。`connected_empty_pipe_waits_for_delayed_frames_in_both_directions` 还检查断开行为。探针未使用用户会话或音频设备。
