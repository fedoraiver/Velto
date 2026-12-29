# 独立通道仍逐条串行执行

[English](ebcdc482-163d-4cbf-8846-cf465499a990-serial-graph.md) | 中文

## 症状与根因

旧的 `SerialSchedule` 中，两条汇入同一总线的独立轨道无法同时执行。拓扑顺序明确了哪些源通道必须先完成，但每条通道都会立即把输出叠加到共享的目标缓冲区。并发写入会产生数据竞争，即使按完成顺序逐一叠加，也会改变浮点加法顺序。任务 086 要求引入并行执行，起因并非播放故障，也没有实测加速数据。

## 修正

在 [dependencies.rs](../../engine/src/audio/graph/dependencies.rs) 中按已启用的连接分层，同时按原来的源通道和连接顺序分别记录各目标的输入。侧链输入和乐器返回也计入依赖。在 [schedule.rs](../../engine/src/audio/graph/schedule.rs) 中，调用线程在每层运行前汇集该层各目标的输入。主输出最后汇集，也保持原顺序。参见 `8583614` 和 `f6202ea`。

设备回调可以重算辅助线程未及时完成的、仅涉及私有数据的可重复任务。实时事件、延迟线更新和插件通信不得重复执行。上一次分派的结果即使已返回，也只能复用其工作区。导出时可以把整个通道独占交给[工作线程](../../engine/src/audio/graph/lane.rs)，等待完成后再收回。

辅助线程在任务中途退出时的故障处理见 [回收预览计划可能传播辅助线程的 panic](f2945e2d-2d75-4b5e-af0a-aea7d8dc9daa-preview-helper-panic.zh.md)。

## 回归与边界

元数据和工作线程检查通过。用 `joins_and_master_keep_serial_order_and_parallel_edges` 覆盖层级交错，用 `fork_overlaps_owner_and_export_adopts_each_branch_once` 检查并发，用 `late_result_is_discarded_across_two_device_passes_and_lane_reuse` 模拟辅助线程刻意延迟。这些用例只用索引和合成任务，无法证明采样值一致、回调满足时限或导出吞吐量提升。未测试音频、插件或设备。
