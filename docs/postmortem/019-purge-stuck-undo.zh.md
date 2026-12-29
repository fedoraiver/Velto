# 019 · 手动清理后撤销停在原地

[English](019-purge-stuck-undo.md) | 中文

## 症状与复现

确认一次会删除中间状态的清理。不相关的速度编辑可能还在历史里，却反复撤销也到不了。

## 原因与修复

删除整步后相邻文本可能相同，栈顶也可能与当前正文相等。保存相同文本不会推进历史。清理成功发布后，对两个栈分别去除相邻重复，再移除等于新正文的栈顶。保留不相邻的重复状态。

## 验证与边界

`purge_rechecks_backup_manifests_and_preserves_independent_recovery` 检查撤销栈是否保留初始文本。[resource_pool_tests.py](../../tools/resource_pool_tests.py) 的 `ordinary_history` 用例在清理后实际执行重做和撤销，逐步核对文件字节。

核对位置 · [purge.rs](../../engine/src/session/resources/purge.rs) · `f0fda43` · `1103ddd`

相关案例 · [018](018-curve-id-reuse-after-undo.zh.md) · [020](020-backup-manifest-only-change.zh.md)
