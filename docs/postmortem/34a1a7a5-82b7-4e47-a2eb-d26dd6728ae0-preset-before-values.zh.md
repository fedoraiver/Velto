# 翻转预设时遗漏同拍的前序值

[English](34a1a7a5-82b7-4e47-a2eb-d26dd6728ae0-preset-before-values.md) | 中文

## 症状与复现

导入同一拍含多条消息的原生控制预设。翻转 Y 或映射值域后，在提交前检查所有值。

## 原因与修复

可见节点只保存最后一条消息，前序消息在 `midi.before` 中。直接转换原生预设（`sampled_preset: false`）时，按相同规则变换前序值并保留顺序。裁剪、重复或水平翻转可能需要采样，采样生成的点不带 MIDI 元数据。

## 验证与边界

`preset_vertical_remap_includes_earlier_messages_at_the_same_beat` 检查隐藏值。要比较数组，只画最后一个值可能看不出错误。

核对位置 · [prepare.rs](../../engine/src/session/curve_io/prepare.rs) · `f818e62`

相关案例 · [MIDI 往返后同一 tick 的最终 CC 值改变](229b565a-773e-4997-b024-662a4bb1dfa5-midi-tick-collision.zh.md)
