# 批准与实时导出发布之间的撤权窗口

[English](efef4565-3e03-423f-a155-a301fa3aad7a-realtime-export-publication.md) | 中文

## 触发条件与根因

在最终授权回复后解除输入准备，目标位置仍可能出现文件。工作线程依赖该回复和旧音频流统计信息的引用。工作线程取得发布权之前，会话仍能改变监听状态。断开通知也可能在控制队列中等待，而会话已开始轮询完成的任务。

## 修正

[工作线程](../../engine/src/audio/realtime_export/writer.rs)刷新并同步临时文件，检查插件是否按时回复。[会话](../../engine/src/exports/realtime.rs)接回文件，核对快照、[原始授权](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.zh.md)、输入、音频流计数和取消状态，随即在同一轮控制操作中发布，保留已有文件。会话不再向工作线程发送最终授权回复。

[套接字读取线程](../../engine/src/main.rs)在断开通知入队前释放唯一的强引用。即使清理仍在排队，会话也能通过弱引用拒绝已观测到断开的连接。[改变监听状态](../../engine/src/session/devices.rs)会立即使原音频流代次失效，在同一轨道解除准备后重新准备也不例外。恢复权限后须重新发起请求。

## 验证与边界

静态核对确认，只有会话能把实时导出的临时文件发布到目标位置。首次编译时，同一闭包既借用会话做校验，又可变借用音频端口安装处理图，触发 `E0500`。改为先完成两次校验再借用端口，随后引擎、界面和协议测试在 macOS arm64 上编译通过。内存检查 `realtime_export_disconnect_before_cleanup_and_reconnect_deny_publication` 和 `realtime_export_monitor_requires_current_permissions_and_owner` 均通过，覆盖断连、连接编号复用、取消与输入归属。尚未验证真实套接字关闭、驱动失联、文件发布和回调用例 `realtime_export_never_borrows_a_replaced_monitor_ring_on_the_same_arm`。读取线程尚未发现对端失联时，弱引用也无法反映这一情况。
