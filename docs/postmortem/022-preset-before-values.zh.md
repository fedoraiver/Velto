# 022 · 翻转预设时遗漏同拍的前序值

[English](022-preset-before-values.md) | 中文

## 症状与复现

导入同一拍含多条消息的原生控制预设。翻转 Y 或映射值域后，在提交前检查所有值。

## 原因与修复

可见节点只保存最后一条消息，前序消息在 `midi.before` 中。按相同规则变换前序值，保留顺序，准备预览时不得丢弃。

## 验证与边界

`preset_vertical_remap_includes_earlier_messages_at_the_same_beat` 检查隐藏值。要比较数组，只画最后一个值可能看不出错误。

核对位置 · [prepare.rs](../../engine/src/session/curve_io/prepare.rs) · `f818e62`

相关案例 · [021](021-midi-tick-collision.zh.md)
