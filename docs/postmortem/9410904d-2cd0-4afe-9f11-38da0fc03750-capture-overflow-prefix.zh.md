# 录音队列溢出时可能丢失写盘期间入队的连续帧

[English](9410904d-2cd0-4afe-9f11-38da0fc03750-capture-overflow-prefix.md) | 中文

## 现象和原因

控制线程写出一批录音时，队列可能被填满。[采集回调](../../engine/src/audio/capture.rs)在首次出现缺口时就停止向本次录音追加帧。[录音轮询](../../engine/src/session/audio_recording.rs)处理完先前的队列快照后发现丢帧，直接进入恢复流程，没有再读队列，遗漏了最后一段连续帧。若此前尚未写入任何帧，恢复流程就会提示没有可恢复的帧，并跳过文件收尾。

## 修复和验证

生产端以 Release 顺序发布首次丢帧，[录音写入端](../../engine/src/session/audio_recording/writer.rs)以 Acquire 顺序读取。发现丢帧后，控制线程最多再取一次该录音的队列快照。两批帧使用相同的倒数、录音区间限制和驱动溢出检查。由于无法确定驱动在哪一帧溢出，控制线程会丢弃受影响的整批帧。本次录音仍会停止并进入恢复流程。

Windows 上的[模拟写入测试](../../engine/src/session/audio_recording/tests.rs)在取快照后追加了 9 帧，并注入一次丢帧。修复前，空快照只保留了 0 帧。修复后，`overflow_after_snapshot_preserves_the_entire_pre_gap_prefix` 在首批为 0 帧和 17 帧时分别保留了 9 帧和 26 帧。另一个用例 `overflow_tail_is_rejected_when_the_driver_overruns_between_snapshots` 只保留了首批 17 帧。两项测试均通过，未使用音频设备。

这些测试控制了事件顺序。硬件时序、录音区间结束后的驱动报错和文件写入中断后的恢复仍待验证。
