# 017 · 混合轨道误报 Missing pattern definition

[English](017-media-missing-pattern.md) | 中文

## 症状与复现

JavaScript 联测中，所有 MIDI 音型都存在，编辑媒体却失败。先在同时含两类片段的轨道上查询真实音型的引用。

## 原因与修复

遍历片段时把媒体实例当成音型用户。查定义前先按来源类型分流，真正缺失的音型仍应报错。

## 验证与边界

`pattern_users_exclude_media_in_mixed_tracks` 要求 `pattern:phrase` 恰有两个用户，排除 `keys:take`。该测试只用工程文本隔离引用计数问题，无需解码媒体。

核对位置 · [media_tests.rs](../../engine/src/edit/media_tests.rs) · `e87a723`

相关案例 · [018](018-curve-id-reuse-after-undo.zh.md)
