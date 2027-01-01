# 非当前版本的 MIDI 片段可能被标为冻结引用

[English](ba52146a-f6fa-408c-aae8-ddad4f131506-frozen-reference-flag.md) | 中文

## 触发条件和原因

一条轨道同时有当前媒体片段、冻结 MIDI 片段和非当前版本的 MIDI 片段。列出资源时，两个 MIDI 片段都可能带有 `frozen: true`。[保留非当前版本的引用](10d50927-9099-406d-b8cc-1c06e0ce5b74-inactive-version-references.zh.md)后，资源列表也能看到第三组片段。原先的标记逻辑假定冻结轨道上的所有 MIDI 片段都属于冻结前的编排。

## 修复

[轨道枚举](../../protocol/src/lib.rs)依次遍历当前、冻结和非当前版本的片段。[资源列表](../../engine/src/resource_pool.rs)只给索引位于 `clips.len()..clips.len() + frozen_clips.len()` 区间内的片段设置冻结标记。三组片段的引用全部保留。

## 验证和边界

[元数据测试](../../engine/src/session/track_versions/tests.rs)使用同一音型的两个引用和一个指向缺失媒体文件的引用，核对三个放置 UID、引用数量和标记。单独运行 `track_versions_only_frozen_placements_have_frozen_resource_references` 已通过。尚未验证冻结渲染和音频处理。
