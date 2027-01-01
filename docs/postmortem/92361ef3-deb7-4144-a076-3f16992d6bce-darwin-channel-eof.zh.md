# 发送方关闭后可能读不到最后一条本机回复

[English](92361ef3-deb7-4144-a076-3f16992d6bce-darwin-channel-eof.md) | 中文

在 Darwin 上，对端关闭后重新设置套接字接收超时，可能在读取缓冲数据或文件尾之前就报参数无效。现按原帧截止时间轮询，再执行非阻塞接收，区分完整末帧和截断。

[`manager.rs`](../../local/src/manager.rs)

`frame_bounds_cover_short_reads_truncation_and_eof` 最初返回 `InvalidInput`，预期为 `UnexpectedEof`。修正后套接字对测试通过。未启动管理器服务。

另见[排队启动时客户端提前超时](cff84b18-7688-450c-bdaf-7ff6abf27654-manager-queue-deadline.zh.md)。
