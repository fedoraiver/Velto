# 重建轨道继承了旧授权

[English](28109ca9-ff95-45dd-8a18-e7edbebc588f-recreated-track-grant.md) | 中文

## 症状与根因

删除轨道后 ID 可能复用。分发时只查工程和文本轨道 ID，会让曾获授权的客户端编辑新对象。

## 修正

每次安装有效工程都[复核权限](../../engine/src/session/participants.rs)，立即移除已消失的轨道。限定范围清空时降为只读，因为不限范围的提案角色也用空轨道列表。接受和撤销前重新鉴权。

## 回归与边界

`recreating_a_track_does_not_restore_write_proposal_or_undo_access` 覆盖 ID 复用，`returning_to_a_project_does_not_restore_grants` 检查切换工程。均为内存检查。
