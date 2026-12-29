# 020 · Identical project text hides a different backup

English | [中文](020-backup-manifest-only-change.zh.md)

## Symptoms and reproduction

Change a resource protection flag without editing the project body. Also inspect the old retention assertion that counted every directory entry as a state stream.

## Cause and fix

A backup includes its own manifest. Text equality misses independent resource changes, and counting files conflates manifests with blobs. Verify the snapshot manifest and read each expected stream through the store.

## Checks and limits

`backups_distinguish_protection_changes_without_text_edits` checks distinct snapshots. `retention_preserves_blobs_and_exposes_history_and_interrupted_copies` verifies both original streams. Four entries can represent two manifests plus two blobs. This does not simulate termination between filesystem operations.

Source · [tests.rs](../../engine/src/session/backups/tests.rs) · `1103ddd`

Related cases · [019](019-purge-stuck-undo.md)
