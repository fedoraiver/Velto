# Automatic backup captures a private working copy

English | [中文](f648b432-289f-4db9-ac8e-b8a9e62ad8df-shared-backup-source.zh.md)

## Symptom and cause

After switching the active session to a desktop draft, the backup worker still took the foreground document and its resource directory. That could put unpublished text in a backup catalog shared by the configuration.

## Correction

The [backup scheduler](../../engine/src/session/backups.rs) obtains source, revision and resource origin from the same published snapshot. The independent keep operation handles private draft persistence.

## Verification and limits

`automatic_backups_use_the_published_package_while_the_desktop_is_editing` and `automatic_backups_coalesce_retain_and_resume_without_duplicate_copies` passed using temporary directories. Existing user backups were not inspected or altered.
