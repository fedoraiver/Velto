# Undoing a track version can move another window’s selection

English | [中文](d2b7a7f1-7b9f-40d5-8f06-1f96a9476b89-track-version-focus.zh.md)

## Trigger and cause

Open two managed connections for one Actor. Duplicate a version in the first window, select a clip on another track in the second and undo there. The original focus check matched the Actor on the history step, so the second window could jump to the first window’s clip. A reconnect could also inherit the old selection. A numeric socket slot can be reused.

## Fix

[Participant registration](../../engine/src/session/participants.rs) assigns a fresh client ID to each binding. [Version history](../../engine/src/session/track_versions.rs) checks that ID before restoring a placement UID after a successful undo or redo. The [history step](../../engine/src/session/history.rs) omits this live state from persisted drafts. [Client contexts](../../engine/src/session/client_context.rs) keep managed version selections local and discard them on disconnect. [Transaction staging](../../engine/src/transaction.rs) ignores shared selection hints in managed sessions and keeps the selection made by a later edit in the same batch. Direct clients still share one selection.

The [header keeps selected notes until the switch commits](f9c999c0-4fcf-468e-aa82-f3171487ec21-version-header-note-selection.md). Resolving focus uses active placements. [Retaining inactive references](./10d50927-9099-406d-b8cc-1c06e0ce5b74-inactive-version-references.md) requires a wider search. See also [following another Actor’s selection](./fe41c10f-83b4-4f55-afdb-466a81439725-following-private-windows.md).

## Verification and limits

The [managed regression](../../engine/src/session/participants/track_versions.rs) exercises peer undo and redo, the original client and a new binding in the original socket slot. The [direct-session tests](../../engine/src/session/track_versions/tests.rs) cover placement UIDs, source conflicts and reopen. Both managed focus cases, including a switch followed by a copy and a copy followed by a rename, passed alongside the direct-session checks. Live sockets, authenticated sessions and native windows remain unverified.
