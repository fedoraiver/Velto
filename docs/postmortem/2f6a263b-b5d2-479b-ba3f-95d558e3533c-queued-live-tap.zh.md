# 排队的松键事件可能让宿主漏掉短音

[English](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.md) | 中文

## 触发条件与根因

首次处理音频片段前，`Voices::begin_block` 可能在同一块中收到按键和正常松键事件。松键会给声部设定有限的结束时间。`6d693f2` 之前，[`Midi::live_note`](../../engine/src/audio/graph/hosted.rs) 只接收 `end == u64::MAX` 的声部。即使队列交付了两个事件，宿主也可能漏掉整个短音。

## 保留首次起音

`6d693f2` 让[输入队列](../../engine/src/audio/live/input.rs)为新声部设置 `fresh` 标记，并区分正常松键和强制取消。[声部处理逻辑](../../engine/src/audio/live.rs)在正常松键时保留待发的起音，在紧急停音或断开连接时取消起音。首个片段处理完毕后清除 `fresh`。有此标记的声部即使已设定结束时间，宿主也会接收。到下一个片段，即使已停止播放，`Midi::finish` 也会发出对应的 Note Off。

## 取消与槽位复用

[取消定时音符](9ba8904e-e33d-4d71-8473-d7059c312531-timed-note-deadlines.zh.md)时还发现了另一条路径。清除 `fresh` 能阻止宿主起音，但即使声部尚未发声，内置乐器仍会收到 12 毫秒的释放段。现在强制停止会移除尚未处理首个片段的声部。正常松键或在首个片段后停止，仍保留释放包络。

正常松键时，生产端会释放槽位，此时消费端可能还没收到该短音。如果另一个音符立即使用同一个槽位，就可能覆盖短音。现在生产端根据各次起音在事件队列中的位置，优先选择没有待发起音的空闲槽位。取消按键时清除对应标记。如果所有空闲槽位都有待发起音，仍可复用已松键的槽位。声部上限仍为 64。

## 验证与限制

修复前，[队列测试](../../engine/src/audio/live/input.rs)复现了声部残留和短音被覆盖的问题。采样率为 48 kHz 时，`queued_tap_preserves_the_attack_only_for_a_normal_release` 检查正常松键后仍保留前 576 帧，取消后则不留声部。`forced_release_preserves_the_tail_after_the_first_fragment` 模拟已处理 128 帧的声部，检查结束时间是否为第 704 帧。连续短音与繁忙队列用例覆盖取消第二次按键、保留其他按住的音符和计数器回绕。

[宿主事件测试](../../engine/src/audio/graph/hosted.rs) `short_live_tap_reaches_host_once_and_releases_on_next_fragment` 检查连续三个 128 帧片段，预期依次为一次 Note On、一次 Note Off、无事件。两个事件的偏移均为零，ID、通道和键号均相同。

队列和宿主事件测试已在 Windows 上通过，未运行插件或渲染音频。仅凭事件顺序无法认定 MODO BASS 现场现象的根因。另见[前台输出流提前关闭](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.zh.md)和 [VST3 重置事件容量](5622bfa1-4e83-4540-9a8f-57d92faf7820-vst3-reset-capacity.zh.md)。
