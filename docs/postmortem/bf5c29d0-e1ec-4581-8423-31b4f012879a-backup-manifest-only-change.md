# Identical project text hides a different backup

English | [中文](bf5c29d0-e1ec-4581-8423-31b4f012879a-backup-manifest-only-change.zh.md)

## Symptoms and reproduction

Change a resource protection flag without editing the project body. Also inspect the old retention assertion that counted every directory entry as a state stream.

## Cause and fix

A backup includes its own manifest. Comparing the text alone misses independent resource changes. Counting files treats manifests as blobs. Verify the snapshot manifest and read each expected stream through the store.

## Checks and limits

`backups_distinguish_protection_changes_without_text_edits` checks distinct snapshots. `retention_preserves_blobs_and_exposes_history_and_interrupted_copies` verifies both original streams. Four entries can represent two manifests plus two blobs. This does not simulate termination between filesystem operations.

Source · [tests.rs](../../engine/src/session/backups/tests.rs) · `1103ddd`

Related cases · [Undo stops advancing after a manual purge](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.md)
