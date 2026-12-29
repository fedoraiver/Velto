# 020 · 正文相同却对应不同备份

[English](020-backup-manifest-only-change.md) | 中文

## 症状与复现

只改资源保护标记，保持工程正文不变。同时检查旧轮替断言是否把目录中的每项都当作状态流。

## 原因与修复

每份备份有独立清单。只比较正文会漏掉资源变化，数文件会混淆清单和数据块。核对快照清单，再通过存储层逐个读取预期状态流。

## 验证与边界

`backups_distinguish_protection_changes_without_text_edits` 核对不同快照。`retention_preserves_blobs_and_exposes_history_and_interrupted_copies` 校验两条原始流。四个目录项可能是两份清单和两个数据块。未模拟文件操作之间强杀进程。

核对位置 · [tests.rs](../../engine/src/session/backups/tests.rs) · `1103ddd`

相关案例 · [019](019-purge-stuck-undo.zh.md)
