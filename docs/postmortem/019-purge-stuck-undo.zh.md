# 019 · 手动清理后撤销停在原地

[English](019-purge-stuck-undo.md) | 中文

## 症状与复现

确认一次会删除中间状态的清理。不相关的速度编辑可能还在历史里，却反复撤销也到不了。

## 原因与修复

删除整步后相邻文本可能相同，栈顶也可能与当前正文相等。保存相同文本不会推进历史。清理成功发布后，对两个栈分别去除相邻重复，再移除等于新正文的栈顶。保留不相邻的重复状态。

## 验证与边界

`purge_rechecks_backup_manifests_and_preserves_independent_recovery` 检查剩余速度编辑能否撤销。应同时检查栈长度和文件字节，只检查清理响应发现不了此问题。

核对位置 · [purge.rs](../../engine/src/session/resources/purge.rs) · `f0fda43` · `1103ddd`

相关案例 · [018](018-curve-id-reuse-after-undo.zh.md) · [020](020-backup-manifest-only-change.zh.md)
