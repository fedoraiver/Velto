# 导出写入器尚未完成刷写就已报告总帧数

[English](5e090841-d5ae-455b-8c9f-4048c5c9116c-export-final-flush.md) | 中文

## 触发条件与原因

缓冲写入器可能先接收最后一块数据，到最后一次刷写时才返回错误。[Pcm](../../engine/src/audio/loudness.rs) 的直接写入路径和第二遍处理路径都在末块被接收后立即写入总帧数。因此，即使没有发布目标文件，失败的任务也可能报告 `written == frames`。另一个可能产生相同现象的原因是[界面将未完成的计数舍入到满值](cbed4e6a-2103-4197-a5a4-5a0fb1d01d88-export-percentage-rounding.zh.md)。

## 修复

[Progress](../../engine/src/audio/wav.rs) 只逐块记录中间进度。`Pcm::finish` 返回后，`render_range` 将最后一次刷写的结果传给 `finish_encoding`。如果刷写失败或工作线程检测到取消请求，就会在写入总帧数前返回。凡是有缓冲的编码器，都要先完成全部收尾步骤，再在这里报告成功。

编码和发布仍是两个步骤。后台任务依旧先同步临时输出、复核处理器并检查取消状态，随后才尝试发布，且不会覆盖其他文件。[队列](../../engine/src/exports.rs)用 `completed` 确认发布成功。

## 验证与限制

[进度回归](../../engine/src/audio/loudness/tests.rs)中的 `loudness_final_count_requires_successful_flush_and_no_cancellation` 使用整数计数和失败的刷写返回值。检查出错后是否保留原计数、取消能否阻止发布，以及刷写成功后能否报告总帧数且仍允许取消。直接写入和双遍处理的 PCM 测试也会检查收尾前的计数。

在 Windows 上按完整名称运行计数回归，结果通过。静态检查确认两条路径共用同一计数逻辑，出错时在发布前返回。PCM 测试仅编译并列出名称。尚未验证真实音频、编码器故障、磁盘错误及发布时的并发竞争。
