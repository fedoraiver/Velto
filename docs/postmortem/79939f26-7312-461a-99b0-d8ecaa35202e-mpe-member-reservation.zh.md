# 同帧普通音符可能提前关掉刚分配的 MPE 成员通道上的音符

[English](79939f26-7312-461a-99b0-d8ecaa35202e-mpe-member-reservation.md) | 中文

## 触发条件与根因

在同一帧内，先让较低槽位的音符带有表情，再让较高槽位的普通音符使用通道 2。在 `59b6a707` 中，MIDI 1.0 转换器把通道 2 分配给第一个起音。即使通道 3 至 16 都空闲，第二个起音也会立即关掉第一个音符并复位它的控制值。交换槽位就会改变结果。固定乐器声部或实时起音也可能引发同样的冲突。

## 修复

[VST2](../../engine/src/plugins/host/vst2/midi.rs) 和 [CLAP MIDI](../../engine/src/plugins/host/clap/process.rs) 现在把同一帧的事件一起传给[成员通道分配器](../../engine/src/plugins/host/shared/mpe.rs)。分配器依次处理释放、普通与固定声部起音、带表情的起音，最后处理表情更新。后续帧仍可收回成员通道。复用前先关掉旧音符，复位它用过的表情维度。迟到的消息必须同时匹配槽位、起音 ID、源通道和键号。

## 验证与限制

[MIDI 字节测试](../../engine/src/plugins/host/shared/mpe/tests.rs)中的 `mpe_members_reserve_plain_live_and_fixed_channels_in_either_slot_order` 覆盖两种槽位顺序，`mpe_members_reset_before_reuse_and_reserve_only_the_current_frame` 检查下一帧。两项测试均通过。分配器先为三个音符保留通道 2、3、4，再为带表情的起音分配通道 5。静态检查确认两条转换路径都传入了整帧事件。接收端行为与听感仍待验证。

另见[分包时保持同帧事件完整](9e804524-7378-443d-b50f-3c91b35c9636-dense-note-packets.zh.md)。
