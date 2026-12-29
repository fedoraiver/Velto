# 前台输出流可能在最后一个实时音符结束前关闭

[English](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.md) | 中文

## 触发条件与根因

停止播放、未踩下延音踏板且没有其他实时任务时，松开最后一个键会立即清空控制线程的按键记录。`6d693f2` 之前，[`Session::release_idle_realtime`](../../engine/src/session/realtime.rs) 此时就可能关闭输出流。两次回调报告之间，按键和松键事件可能还在排队。即使回调已消费这两个事件，延迟输出的音频和乐器尾音也可能尚未播完。

## 等待回调报告

`6d693f2` 让 [`Input::publish`](../../engine/src/audio/live/input.rs) 统计入队事件数，让 [`Voices::begin_block`](../../engine/src/audio/live.rs) 统计已消费事件数。[`Device::write`](../../engine/src/audio.rs) 在混音后一起报告已消费数量和活动状态。只要两项计数不一致，或报告显示仍在播放、实时输入仍活跃或 `live_tail` 尚未耗尽，`Report::draining` 就会阻止关闭输出流。等待范围涵盖输出延迟和宿主预留的尾音时长。

这项额外等待只适用于已有输出流的前台会话。显式切换至后台或休眠模式会跳过这项等待。没有输出端点的队列也没有需要保留的输出流。

## 静态核对与限制

逐步核对[音频测试](../../engine/src/audio.rs)中的 `idle_output_waits_for_the_last_live_event_and_its_tail`，判定条件与各阶段的断言一致。事件数为零且空闲时允许关闭。发布两个事件后，旧报告失效。新报告即使确认已消费两个事件，只要仍处于活动状态就继续等待。计数保持一致且转为空闲后，才再次允许关闭。

本次未运行该用例，也未测量输出流关闭时机或实际尾音衰减。仅凭该判定条件无法认定 MODO BASS 现场现象的根因。另见[短音丢失](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.zh.md)和 [VST3 重置事件容量](5622bfa1-4e83-4540-9a8f-57d92faf7820-vst3-reset-capacity.zh.md)。
