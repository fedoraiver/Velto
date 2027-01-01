# 手动清理后撤销停在原地

[English](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.md) | 中文

## 症状与复现

确认清理，删除一个中间状态。即使历史中还保留着一项无关的速度修改，反复撤销也可能无法回到那一步。

## 原因与修复

删除整步后相邻文本可能相同，栈顶也可能与当前正文相等。保存相同文本不会推进历史。清理成功发布后，对两个栈分别去除相邻重复，再移除等于新正文的栈顶。保留不相邻的重复状态。

## 验证与边界

`purge_rechecks_backup_manifests_and_preserves_independent_recovery` 检查撤销栈是否保留初始文本。[resource_pool_tests.py](../../tools/resource_pool_tests.py) 的 `ordinary_history` 用例在清理后实际执行重做和撤销，逐步核对文件字节。

核对位置 · [purge.rs](../../engine/src/session/resources/purge.rs) · `f0fda43` · `1103ddd`

相关案例 · [撤销后重新导入或烘焙撞上保留源 ID](3e883f19-865b-4ef6-9994-7a2ca0005ca6-curve-id-reuse-after-undo.zh.md) · [正文相同却对应不同备份](bf5c29d0-e1ec-4581-8423-31b4f012879a-backup-manifest-only-change.zh.md)
