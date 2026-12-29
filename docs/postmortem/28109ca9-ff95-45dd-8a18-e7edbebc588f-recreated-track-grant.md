# A recreated track inherits a previous grant

English | [中文](28109ca9-ff95-45dd-8a18-e7edbebc588f-recreated-track-grant.zh.md)

## Symptom and cause

Track IDs may be reused after deletion. Checking only the project and textual track ID at dispatch lets a previously granted client edit the new object.

## Correction

[Reconcile grants](../../engine/src/session/participants.rs) on every valid project installation. Remove missing tracks immediately. Downgrade exhausted scoped grants to read because an unrestricted proposal role also uses an empty track list. Recheck authorization before acceptance and undo.

## Regression and limits

`recreating_a_track_does_not_restore_write_proposal_or_undo_access` covers reuse. `returning_to_a_project_does_not_restore_grants` checks a project change. Both are in-memory checks.
