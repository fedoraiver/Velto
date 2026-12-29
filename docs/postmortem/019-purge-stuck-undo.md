# 019 · Undo stops advancing after a manual purge

English | [中文](019-purge-stuck-undo.zh.md)

## Symptoms and reproduction

Confirm a purge that removes an intermediate state. An unrelated tempo edit can remain in history but become unreachable by repeated Undo.

## Cause and fix

The discarded step made adjacent texts equal, or left the current text on top. Saving equal text is a no-op and cannot advance history. After successful publication, deduplicate consecutive entries on both stacks and remove a top entry equal to the new current text. Preserve nonadjacent repeats.

## Checks and limits

`purge_rechecks_backup_manifests_and_preserves_independent_recovery` checks that the remaining tempo edit can be undone. Inspect both stack lengths and file bytes. Checking only the purge response misses this failure.

Source · [purge.rs](../../engine/src/session/resources/purge.rs) · `f0fda43` · `1103ddd`

Related cases · [018](018-curve-id-reuse-after-undo.md) · [020](020-backup-manifest-only-change.md)
