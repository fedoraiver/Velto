# A recreated track inherits a previous grant

English | [中文](28109ca9-ff95-45dd-8a18-e7edbebc588f-recreated-track-grant.zh.md)

## Symptom and cause

A new track can reuse a deleted track's ID. Checking only the project and textual track ID at dispatch lets a previously granted client edit the new object.

## Correction

[Reconcile grants](../../engine/src/session/participants.rs) on every valid project installation. Remove missing tracks immediately. Downgrade exhausted scoped grants to read because an unrestricted proposal role also uses an empty track list. Recheck authorization before acceptance and undo.

## Regression and limits

`recreating_a_track_does_not_restore_write_proposal_or_undo_access` covers reuse. `returning_to_a_project_does_not_restore_grants` checks a project change. Both are in-memory checks.

## Follow-up on Actor grants across connections

In a managed session, the engine removes a deleted track from scoped grants on [all live connections](../../engine/src/session/participants.rs) and in [stored Actor records](../../engine/src/session/actors.rs), including those of offline Actors. A grant scoped to tracks `a` and `b` retains only `b` after deletion of `a`. Removing the last authorized track reduces the role to `viewer` and clears the granted capabilities. Reusing a track ID cannot restore access.

For the same original project path and persisted project ID, rebinding with a valid `credential` restores the same Actor and its remaining grants. A matching display name alone creates a new `viewer`. If the project ID was temporary, reopening generates a different ID and the old credential cannot recover the previous grants.

The [connection tests](../../engine/src/session/participants/tests.rs) include `losing_the_last_track_downgrades_scoped_grants_and_preserves_bindings`. The [Actor tests](../../engine/src/session/actors/tests.rs) cover offline deletion, rebinding and temporary IDs in `offline_track_scopes_shrink_without_reviving_recreated_tracks`, `a_new_session_restores_same_name_grants_only_by_credential` and `reopening_without_a_persisted_project_id_does_not_inherit_grants`.
