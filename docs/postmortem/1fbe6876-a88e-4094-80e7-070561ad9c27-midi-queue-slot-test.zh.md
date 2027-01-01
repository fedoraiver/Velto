# 取消事件测试假定每次起音都复用零号槽位

[English](1fbe6876-a88e-4094-80e7-070561ad9c27-midi-queue-slot-test.md) | 中文

## 触发条件与原因

在消费起音事件前，先后跨处理器改序和工程切换排入两个起音。原测试要求两次起音都使用零号槽位。[分配器](../../engine/src/audio/live/input.rs)可以在正常松键后保留尚未消费的起音，也可以回收已取消的槽位。需要保证的是取消操作对应正确的起音。

## 修复与检查

[回归用例](../../engine/src/audio/midi_chain/live_tests.rs) `midi_chain_reorder_and_project_switch_invalidate_only_the_old_attacks` 现在读取每次起音的槽位，核对相应的停止掩码和取消标记。隔离取消回归通过。静查确认分配器以及正常松键与取消的区别均未改变。未运行音频回调或托管乐器。另见[原有的排队短按问题](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.zh.md)和[初始化时的踏板状态](aabf3d16-a318-469c-82ed-904a2a447a0e-midi-first-pedal.zh.md)。
