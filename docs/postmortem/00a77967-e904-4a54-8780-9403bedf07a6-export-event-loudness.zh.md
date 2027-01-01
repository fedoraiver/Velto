# 导出事件遗漏了请求的响度设置

[English](00a77967-e904-4a54-8780-9403bedf07a6-export-event-loudness.md) | 中文

## 触发条件与根因

批次指定了响度设置时，自动化客户端收到的导出元数据可能与关闭响度调整时完全相同。[事件构造函数](../../engine/src/automation/events.rs)复制了实时标记和输入轨道，却没有接收批次和任务保存的可选设置。漏掉这些设置并不影响[实时写入器如何处理采集的数据块](c3c32edc-d293-4258-a590-ffb541316397-realtime-export-loudness.zh.md)。

## 修正

提交时读取批次设置，重试和状态变化时读取任务保存的设置。仅在有设置时加入 `loudness`。[设置类型](../../protocol/src/loudness.rs)会省略未指定的字段。保留实时输入的轨道 ID。任务还包含私有路径，因此不能把整个任务复制到事件中。

## 验证与限制

两项[元数据测试](../../engine/src/automation/events/tests.rs)均在 macOS arm64 上通过。`realtime_export_job_and_event_metadata_preserve_track_only` 检查了关闭响度调整时的原有事件内容。`export_metadata_keeps_loudness_and_realtime_input_without_private_paths` 逐项比对了两种对象的完整内容，分别是只有响度设置的对象，以及带监听轨的实时任务经过序列化后生成的对象。三个调用点均已检查源码。测试没有连接客户端或执行导出。
