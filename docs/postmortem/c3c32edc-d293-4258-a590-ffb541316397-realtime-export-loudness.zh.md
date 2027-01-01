# 实时导出可能跳过请求的响度调整

[English](c3c32edc-d293-4258-a590-ffb541316397-realtime-export-loudness.md) | 中文

## 触发条件与根因

批量导出可以同时请求实时采集和目标响度或真峰值上限。集成时检查源码发现，[实时写入器](../../engine/src/audio/realtime_export/writer.rs)把采集的数据块直接交给文件格式写入器。队列保留了设置，但只有普通写入器把样本交给 [Pcm](../../engine/src/audio/loudness.rs) 处理。因此，即使对话框显示正确，实时导出的文件也可能没有应用这些设置。

## 修正

开始采集前，为每个输出创建一个 `Pcm`，传入包含尾音的总帧数。时钟仍由设备提供。工作线程只从采集队列读取一遍数据块，沿用原来的文件头和分块写入逻辑。关闭响度调整时，数据块原样通过。开启时，工作线程使用私有临时文件完成第二遍处理。

先结束 `Pcm` 处理，检查最后一次缓冲区刷新和文件同步，再复核宿主和采集状态。[普通写入器的刷新检查](5e090841-d5ae-455b-8c9f-4048c5c9116c-export-final-flush.zh.md)用在实时任务上会过早把计数置满。只有[会话确认发布成功且未覆盖已有文件](efef4565-3e03-423f-a155-a301fa3aad7a-realtime-export-publication.zh.md)后，计数才能达到总帧数。冻结和片段合并仍拒绝响度设置。[事件元数据](00a77967-e904-4a54-8780-9403bedf07a6-export-event-loudness.zh.md)需要单独检查。

## 验证与限制

macOS arm64 上锁定依赖的离线测试编译通过。[批次测试](../../engine/src/exports/tests.rs) `realtime_loudness_batch_keeps_the_input_and_bounds_the_complete_tail` 接受恰好达到帧数上限的请求，拒绝多一帧的请求。[无窗对话框测试](../../ui/src/exports.rs) `realtime_export_pointer_selects_only_the_current_monitor` 保留了所选输入和显式设置。[进度测试](../../engine/src/audio/loudness/tests.rs) `loudness_final_count_requires_successful_flush_and_no_cancellation` 使用计数器和合成的刷新结果。三项均通过。

我们核对了源码，确认了写入和发布检查的先后顺序。这些测试没有采集音频、运行处理器、测量响度、启动宿主或发布实时导出文件。
