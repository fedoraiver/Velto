# 切换预设后演奏层丢失或残留旧命令

[English](d0be486e-cdd5-4d39-849c-9972fb9989e4-masked-performance-layer.md) | 中文

## 症状与复现

FL Studio 用 F9 调出混音器，工厂配置把同一键用于按住鼓层。分别选择两种层优先级，切换到另一套再切回来。

## 原因与修复

只保存当前胜出的行会丢掉暂时被遮蔽的层，照搬上套所有行又会残留旧命令。分开保存演奏层选择和预设条目，预览和实际启用共用优先级结果。

## 验证与边界

`switching_layouts_keeps_masked_layers_but_leaves_preset_commands_behind` 通过。还要检查切换键盘层时是否释放了仍按住的触发键。暂时被遮蔽的绑定必须能恢复，用户明确删除的条目不得恢复。

核对位置 · [tests.rs](../../protocol/src/keyboard/presets/tests.rs) · `d4049e1`

相关案例 · [重启后已清空的快捷键又出现](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.zh.md)
