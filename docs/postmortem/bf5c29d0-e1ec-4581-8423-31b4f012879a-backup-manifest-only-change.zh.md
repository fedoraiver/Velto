# 正文相同却对应不同备份

[English](bf5c29d0-e1ec-4581-8423-31b4f012879a-backup-manifest-only-change.md) | 中文

## 症状与复现

只改资源保护标记，保持工程正文不变。同时检查旧轮替断言是否把目录中的每项都当作状态流。

## 原因与修复

每份备份有独立清单。只比较正文会漏掉资源变化。只统计文件数量则会把清单也当作数据块。核对快照清单，再通过存储层逐个读取预期状态流。

## 验证与边界

`backups_distinguish_protection_changes_without_text_edits` 核对不同快照。`retention_preserves_blobs_and_exposes_history_and_interrupted_copies` 校验两条原始流。四个目录项可能是两份清单和两个数据块。未模拟文件操作之间强杀进程。

核对位置 · [tests.rs](../../engine/src/session/backups/tests.rs) · `1103ddd`

相关案例 · [手动清理后撤销停在原地](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.zh.md)
