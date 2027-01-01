# 首次安装 MIDI 处理计划可能抬起已踩下的延音踏板

[English](aabf3d16-a318-469c-82ed-904a2a447a0e-midi-first-pedal.md) | 中文

## 触发条件与原因

在已启用 MIDI 处理器的轨道上，第一次打开输出流前踩下 CC64 踏板。[打开输出](../../engine/src/session/realtime.rs)时可能先接入待处理的控制值，再安装首个计划。[实时音符输入](../../engine/src/session/midi_input.rs)则可能先安装计划。控制值先到达时，将首个计划与空映射比较会把初始化误判为一次编辑。[输入状态同步](../../engine/src/audio/live/input.rs)随即释放踏板，接下来的音符在松键时就会结束。

## 修复与检查

[实时映射](../../engine/src/audio/midi_chain.rs)先检查是否已有工程快照，再报告处理链变化。此后更改生效的处理器仍会释放该轨的延音和踏板。更换工程会清除所有旧的保持状态。

[队列回归](../../engine/src/audio/midi_chain/live_tests.rs) `midi_chain_first_plan_keeps_the_pedal_in_both_attach_orders` 检查两种顺序下的移调、踩住踏板时松键和最终释放。隔离运行时两种顺序都通过了测试。静态检查确认两条路径使用相同的映射。尚未验证设备启动和实际延音听感。另见[按排队起音的槽位核对取消事件](1fbe6876-a88e-4094-80e7-070561ad9c27-midi-queue-slot-test.zh.md)。
