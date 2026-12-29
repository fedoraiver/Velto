# Undo stops advancing after a manual purge

English | [中文](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.zh.md)

## Symptoms and reproduction

Confirm a purge that removes an intermediate state. An unrelated tempo edit can remain in history but become unreachable by repeated Undo.

## Cause and fix

The discarded step made adjacent texts equal, or left the current text on top. Saving equal text is a no-op and cannot advance history. After successful publication, deduplicate consecutive entries on both stacks and remove a top entry equal to the new current text. Preserve nonadjacent repeats.

## Checks and limits

`purge_rechecks_backup_manifests_and_preserves_independent_recovery` checks that the undo stack retains the initial text. The `ordinary_history` case in [resource_pool_tests.py](../../tools/resource_pool_tests.py) actually performs redo and undo after the purge, checking the file bytes at each step.

Source · [purge.rs](../../engine/src/session/resources/purge.rs) · `f0fda43` · `1103ddd`

Related cases · [Reimport or bake collides with a source retained after undo](3e883f19-865b-4ef6-9994-7a2ca0005ca6-curve-id-reuse-after-undo.md) · [Identical project text hides a different backup](bf5c29d0-e1ec-4581-8423-31b4f012879a-backup-manifest-only-change.md)
