# MIDI 往返后同一 tick 的最终 CC 值改变

[English](229b565a-773e-4997-b024-662a4bb1dfa5-midi-tick-collision.md) | 中文

## 症状与复现

让两个控制点的拍位不同，但在 480 PPQ 下舍入到同一 tick，并让后点原始序号更小。检查该 tick 最终保留哪个值。

## 原因与修复

只按舍入后的 tick 和文件原序排序，会颠倒编辑后已错开时刻的点。同一 tick 内先按精确拍位排，真正同拍才用原序打破平局。

## 验证与边界

`controls_rounding_to_one_tick_keep_chronology_and_same_beat_wire_order` 用 MIDI 文件元数据检查两种情况。未测硬件时序或实际声音。

核对位置 · [export.rs](../../engine/src/midi/export.rs) · `f818e62`

相关案例 · [翻转预设时遗漏同拍的前序值](34a1a7a5-82b7-4e47-a2eb-d26dd6728ae0-preset-before-values.zh.md)
