# 冻结的媒体仍持有 ARA 引用

[English](112427a5-4a18-48fa-9524-e122f48e5f10-frozen-media-ara-references.md) | 中文

## 触发条件与根因

[轨道冻结](../hosted-freeze.zh.md)可以保留带有已旁通 ARA 绑定的媒体。原有放置实例会移出活动列表。单个媒体源的删除和重链检查只查看了活动实例。复制轨道时，分配新 ARA 修改 ID 的逻辑也只识别 `media_clip`。因此，冻结轨道的副本可能沿用原修改 ID，检查也可能漏掉仍被引用的媒体源。

## 修正

[媒体编辑](../../engine/src/edit/media.rs)检查所有保留的放置实例。[复制轨道](../../engine/src/edit.rs)和[移除 UID](../../engine/src/edit/clips.rs)时都识别 `frozen_media_clip`。副本保留媒体源、归档摘要和旁通设置，并获得独立的修改 ID。[资源统计](../../engine/src/resource_pool.rs)保留归档引用，且只给冻结区间内的实例添加冻结标记。播放和普通片段选择仍只使用活动实例。

## 验证与边界

[ARA 元数据测试](../../engine/src/edit/ara/tests.rs)核对媒体源和归档、不同的修改 ID、旁通、删除、重链，以及活动实例查找是否排除了冻结片段。[历史测试](../../engine/src/session/changes/tests.rs)要求对冻结媒体的两个方向的变更都使用全局撤销。[合并测试](../../engine/src/session/merge/objects.rs)检查保留的非活动实例不能成为当前编辑目标。

这三项测试在 macOS arm64 上使用合成工程文本通过。未加载 ARA 扩展、读取归档或处理媒体。

相关案例 · [启用的插件导致冻结无法提交](c2e0d433-27bd-4349-a9a8-f6bf9af28c3b-hosted-freeze-bypass.zh.md)
