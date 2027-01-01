# 快照身份与历史权限

[English](aade1e97-7b82-44f2-aeea-980f99535e77-mix-snapshot-history-scope.md) | 中文

## 触发条件与根因

首次保存会写入轨道身份行和一组控件值。第二套快照可以复用这些身份，无需再次写入轨道身份行。如果索引无法识别这些声明，选择性撤销就无法复原原文。如果没有记录对身份行的依赖，撤销第一次保存可能使第二套快照失效。

仅检查命令还会漏掉通过草稿发布和历史操作产生的变化。只比较解析后的值，无法发现仅改动受保护行空白字符的编辑。

## 修正

[行索引](../../engine/src/session/changes/rows.rs)用快照 ID 标识声明头，用快照 ID 和轨道 ID 标识每条快照记录，用轨道 ID 标识现有轨道的 UID。[变更跟踪](../../engine/src/session/changes/effects.rs)记录每条快照记录对声明头和轨道 UID 的依赖。[草稿合并](../../engine/src/session/changes/rebase.rs)将这些声明视为结构变更。

[直接编辑和批量编辑](../../engine/src/session/participants/access.rs)都要求全工程范围的 `edit` 和 `structure` 权限，预览也一样。[历史检查](../../engine/src/session/participants/undo.rs)对比快照集合和现有轨道的 UID。[草稿检查](../../engine/src/session/participants/drafts/source.rs)还会按照当前授权，逐字节对比受保护的源文本行。切换混音时的独立身份检查见[替换后的轨道可能继承旧混音](d0b51067-10d6-40e1-a144-6ba3f2b7fd49-mix-snapshot-track-identity.zh.md)。

## 验证与边界

两项[临时会话回归](../../engine/src/session/mix_snapshots/tests.rs)在 Apple 芯片的 Mac 上通过。`managed_history_preserves_snapshot_rows_and_protects_identity_after_scope_changes` 验证后续快照会阻止移除它依赖的 UID，随后收紧权限，确认选择性撤销和对受保护文本的编辑均被拒绝。`scoped_edits_cannot_recall_a_global_mix_directly_or_in_a_batch` 检查直接请求、预览和事务的权限。这些测试使用临时 Actor 存储和内存中的测试密钥，未使用生产环境的 Manager、真实账户或远程客户端。
