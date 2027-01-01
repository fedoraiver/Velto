# 重建轨道继承了旧授权

[English](28109ca9-ff95-45dd-8a18-e7edbebc588f-recreated-track-grant.md) | 中文

## 症状与根因

新轨道可以复用已删除轨道的 ID。分发时只查工程和文本轨道 ID，会让曾获授权的客户端编辑新对象。

## 修正

每次安装有效工程都[复核权限](../../engine/src/session/participants.rs)，立即移除已消失的轨道。限定范围清空时降为只读，因为不限范围的提案角色也用空轨道列表。接受和撤销前重新鉴权。

## 回归与边界

`recreating_a_track_does_not_restore_write_proposal_or_undo_access` 覆盖 ID 复用，`returning_to_a_project_does_not_restore_grants` 检查切换工程。均为内存检查。

## 多个连接间的 Actor 授权补充

在托管会话中，引擎会从[所有在线连接](../../engine/src/session/participants.rs)和[已保存的 Actor 记录](../../engine/src/session/actors.rs)的限定授权范围中移除已删除的轨道，离线 Actor 也在内。若原授权仅涵盖轨道 `a` 和 `b`，删除 `a` 后只保留 `b`。删除最后一条获授权的轨道后，角色降为 `viewer`，已授予的能力随之清空。复用轨道 ID 无法恢复权限。

原工程路径和已持久化的工程 ID 都相同时，使用有效的 `credential` 续绑会保留同一 Actor 及其剩余授权。仅凭相同的显示名绑定会新建一个 `viewer`。若工程 ID 是临时的，重新打开时会生成不同的 ID，旧凭据无法恢复原有授权。

[连接测试](../../engine/src/session/participants/tests.rs)包括 `losing_the_last_track_downgrades_scoped_grants_and_preserves_bindings`。[Actor 测试](../../engine/src/session/actors/tests.rs)中的 `offline_track_scopes_shrink_without_reviving_recreated_tracks`、`a_new_session_restores_same_name_grants_only_by_credential` 和 `reopening_without_a_persisted_project_id_does_not_inherit_grants` 分别覆盖离线期间删除轨道、凭据续绑和临时工程 ID。
