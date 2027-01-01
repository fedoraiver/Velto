# 切出后的驱动溢出导致录音尾段丢失

[English](052525d4-4341-409c-bfb1-32a8e33ab7dc-punch-out-overruns.md) | 中文

## 症状与根因

回调已接收整个切入范围的数据。在控制端下次轮询前，仍处于准备状态的输入发生溢出，导致已入队的尾段失效。帧数上限按录音设置，溢出检查却仍使用输入流的实时计数。起始计数的采样时间也过早，包含了准备文件和队列的过程。

## 修正

[输入采集模块](../../engine/src/audio/capture.rs)在发布录音订阅时读取起始计数，在接收最后一批数据时读取终值。在最后一批的任何帧入队前，已有的计时报告就会发布这一终值。[录音处理逻辑](../../engine/src/session/audio_recording.rs)先对队列取快照，再读取实时计数，最后优先采用已发布的终值。窗口内发生溢出时仍拒收边界不明的那批数据。保留独立的队列丢帧计数和两次有界读取连续前段的逻辑。

## 验证与边界

在 macOS arm64 上，`capture_span_uses_callback_starts_and_excludes_frames_after_punch_out` 和 [`punch_out_excludes_only_overruns_after_the_last_accepted_block`](../../engine/src/session/audio_recording/tests.rs) 使用合成时间戳和计数器通过验证。截止后发生溢出时保留完整尾段，窗口内溢出或尚无终值且计数变化时只保留先前的 17 帧。两项队列溢出快照回归也已通过。未验证实际驱动事件顺序和手动停止时的并发情况。
