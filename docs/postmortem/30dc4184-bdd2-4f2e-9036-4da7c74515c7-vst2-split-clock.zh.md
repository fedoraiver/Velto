# 分段自动化使音乐位置偏移

[English](30dc4184-bdd2-4f2e-9036-4da7c74515c7-vst2-split-clock.md) | 中文

## 症状与根因

插件可在每个自动化分界查询时钟。沿用块首速度推算拍位会在速度渐变时偏移。延迟还可能让两个处理器处在不同小节。

## 修正

控制线程准备速度渐变数据，每次提交按输入延迟选取时间段。[time.rs](../../engine/src/plugins/host/vst2/time.rs) 按绝对帧计算 PPQ、即时速度和小节起点。停播时保持时钟位置不变。最初的修复要求工作进程协议 11 的两端同步更新。另见[后续协议变更](2e217b91-7944-4692-ad78-c560963d9055-note-layout-version.zh.md)。

## 回归与边界

`automation_split_clocks_match_absolute_project_frames` 与 `stopped_clock_is_pinned_and_invalid_split_metadata_is_rejected` 跨边界比较时间元数据，均已通过。未处理音频或验证原生插件同步。
