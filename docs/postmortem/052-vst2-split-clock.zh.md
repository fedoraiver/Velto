# 052 · 分段自动化使音乐位置偏移

[English](052-vst2-split-clock.md) | 中文

## 症状与根因

插件可在每个自动化分界查询时钟。沿用块首速度推算拍位会在速度渐变时偏移。延迟还可能让两个处理器处在不同小节。

## 修正

[time.rs](../../engine/src/plugins/host/vst2/time.rs) 按绝对帧计算 PPQ、即时速度及小节起点。控制线程按输入延迟提供数量有界的时间段，停播时固定位置。工作进程协议 11 的两端必须同步更新。

## 回归与边界

`automation_split_clocks_match_absolute_project_frames` 与 `stopped_clock_is_pinned_and_invalid_split_metadata_is_rejected` 跨边界比较时间元数据，均已通过。未处理音频或验证原生插件同步。
