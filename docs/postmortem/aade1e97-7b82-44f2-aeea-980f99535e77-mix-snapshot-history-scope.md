# Snapshot identity and history permissions

English | [中文](aade1e97-7b82-44f2-aeea-980f99535e77-mix-snapshot-history-scope.zh.md)

## Trigger and cause

A first save writes track identity rows and a block of saved values. A second snapshot can reuse the same identities without writing the track rows again. An index that does not recognize these declarations cannot recover the original text for selective undo. Without a dependency on the identity row, reversing the first save could invalidate the second snapshot.

Checking only the command also misses changes made through draft publication and history. A comparison of parsed values alone cannot detect a whitespace-only edit to a protected row.

## Correction

The [row index](../../engine/src/session/changes/rows.rs) keys the header by snapshot ID, each saved row by snapshot and track IDs, and the live UID by track ID. [Change tracking](../../engine/src/session/changes/effects.rs) records each saved row's dependencies on its header and the track's UID. [Draft merging](../../engine/src/session/changes/rebase.rs) treats these declarations as structural.

[Direct and batched edits](../../engine/src/session/participants/access.rs) require global `edit` and `structure`, including previews. [History checks](../../engine/src/session/participants/undo.rs) compare the snapshot collection and live UIDs. [Draft checks](../../engine/src/session/participants/drafts/source.rs) also compare protected source rows byte for byte under the current grant. See [track ID reuse during recall](d0b51067-10d6-40e1-a144-6ba3f2b7fd49-mix-snapshot-track-identity.md) for the separate identity check.

## Verification and limits

Two [temporary-session regressions](../../engine/src/session/mix_snapshots/tests.rs) passed on Apple silicon. `managed_history_preserves_snapshot_rows_and_protects_identity_after_scope_changes` checked that a later snapshot blocks removal of its UID, then narrowed the grant and verified rejection of selective undo and edits to protected text. `scoped_edits_cannot_recall_a_global_mix_directly_or_in_a_batch` checked direct, preview and transaction permissions. These checks used a temporary Actor store and an in-memory test key. They did not exercise a production Manager, real accounts or remote clients.
