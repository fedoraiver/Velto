# 自动备份采集到个人工作副本

[English](f648b432-289f-4db9-ac8e-b8a9e62ad8df-shared-backup-source.md) | 中文

## 症状与原因

会话切到桌面草稿后，备份任务仍然读取前台文档及其资源目录。未发布的文本可能由此进入同一配置共用的备份目录。

## 修正

[备份调度](../../engine/src/session/backups.rs)从同一份已发布快照取得源码、修订和资源目录。保留个人草稿由独立的保留操作负责。

## 验证与限制

`automatic_backups_use_the_published_package_while_the_desktop_is_editing` 和 `automatic_backups_coalesce_retain_and_resume_without_duplicate_copies` 已在临时目录中通过。没有检查或改动用户已有备份。
