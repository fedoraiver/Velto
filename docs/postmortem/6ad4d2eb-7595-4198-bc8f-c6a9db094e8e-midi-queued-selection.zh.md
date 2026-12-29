# 排队中的 MIDI 按键误跟随后续选轨

[English](6ad4d2eb-7595-4198-bc8f-c6a9db094e8e-midi-queued-selection.md) | 中文

## 症状与复现

向 `selected_track` 队列送入按下事件，在轮询前切换轨道，再松键。还要覆盖清空队列前连续切换两次轨道的情况。

## 原因与修复

仅在消费队列时解析轨道，会将较晚的选择套用到较早的按下事件上。恢复桌面编辑上下文后，按输入流位置标记选轨边界，自动化和外部修改后也要同步。按下时使用所属区间的轨道，释放时保留原目标。自动发现和重连属于另行增加的需求。

## 验证与限制

使用内存驱动运行 `queued_presses_keep_each_selection_and_release_the_original_targets` 和 `reconnect_discards_queued_packets_pedal_holds_and_duplicate_attacks`，检查事件归属和清理。未实测硬件时序、现场声音或驱动重连。

源码 · [mod.rs](../../engine/src/session/midi_ports/mod.rs) · [session.rs](../../engine/src/session.rs) · `8d0943a`
