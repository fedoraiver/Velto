# 混合轨道误报 Missing pattern definition

[English](a33e368d-0726-440a-9df8-01db2a017377-media-missing-pattern.md) | 中文

## 症状与复现

JavaScript 联测中，所有 MIDI 音型都存在，编辑媒体却失败。先在同时含两类片段的轨道上查询真实音型的引用。

## 原因与修复

检查引用时，系统把媒体片段也计入了音型的使用者。查定义前先按来源类型分流，真正缺失的音型仍应报错。

## 验证与边界

`pattern_users_exclude_media_in_mixed_tracks` 要求 `pattern:phrase` 恰有两处引用，且不计入 `keys:take`。该测试只用工程文本隔离引用计数问题，无需解码媒体。

核对位置 · [media_tests.rs](../../engine/src/edit/media_tests.rs) · `e87a723`

相关案例 · [撤销后重新导入或烘焙撞上保留源 ID](3e883f19-865b-4ef6-9994-7a2ca0005ca6-curve-id-reuse-after-undo.zh.md)
