# 排队的松键事件可能让宿主漏掉短音

[English](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.md) | 中文

## 触发条件与根因

首次处理音频片段前，`Voices::begin_block` 可能在同一块中收到按键和正常松键事件。松键会给声部设定有限的结束时间。`6d693f2` 之前，[`Midi::live_note`](../../engine/src/audio/graph/hosted.rs) 只接收 `end == u64::MAX` 的声部。即使队列交付了两个事件，宿主也可能漏掉整个短音。

## 保留首次起音

`6d693f2` 让[输入队列](../../engine/src/audio/live/input.rs)为新声部设置 `fresh` 标记，并区分正常松键和强制取消。[声部处理逻辑](../../engine/src/audio/live.rs)在正常松键时保留待发的起音，在紧急停音或断开连接时取消起音。首个片段处理完毕后清除 `fresh`。有此标记的声部即使已设定结束时间，宿主也会接收。到下一个片段，即使已停止播放，`Midi::finish` 也会发出对应的 Note Off。

## 静态核对与限制

源码与断言在两处边界上一致。`queued_tap_preserves_the_attack_only_for_a_normal_release` 检查两个事件均已消费，且只有正常松键才保留 `fresh`。采样率为 48 kHz 时，两条路径都把结束时间设在第 576 帧。`short_live_tap_reaches_host_once_and_releases_on_next_fragment` 检查连续三个 128 帧片段，预期依次为一次 Note On、一次 Note Off、无事件。两个事件的偏移均为零，ID、通道和键号均相同。

本次未运行这两个用例。仅凭事件顺序无法认定 MODO BASS 现场现象的根因。另见[前台输出流提前关闭](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.zh.md)和 [VST3 重置事件容量](5622bfa1-4e83-4540-9a8f-57d92faf7820-vst3-reset-capacity.zh.md)。
