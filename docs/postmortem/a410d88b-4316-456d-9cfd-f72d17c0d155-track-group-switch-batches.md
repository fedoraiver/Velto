# Toggling several selected members can reverse a linked edit

English | [中文](a410d88b-4316-456d-9cfd-f72d17c0d155-track-group-switch-batches.zh.md)

## Trigger and cause

Select two tracks with opposite mute states and toggle their linked mute. Generating an inverse value for each selected track produces contradictory writes. The last request can reverse the first. A separate shortcut for consecutive clear requests only considered the named tracks, so it could leave linked switches on.

## Fix

The [selection action](../../engine/src/automation/common_edits.rs) takes the first selected member in project order for each active switch link. Paused and unlinked controls still toggle independently. [Switch edits](../../engine/src/edit/track_groups/mix.rs) propagate the requested value even when the first track already matches. Clear batches collect mute and solo targets separately. Keep explicit transaction edits in order so a later request can deliberately change a previous value.

## Checks and limits

The [selection and transaction tests](../../engine/src/edit/track_groups/tests/transactions.rs) passed with reversed selection order, mixed states, paused links, explicit overrides and one-step undo. The [switch tests](../../engine/src/edit/track_groups/tests.rs) compared repeated clears with a single direct request for each combination of links. These tests used synthetic documents and did not exercise physical controllers. See [permissions for implicit solo changes](cafbb9c9-0358-4668-acff-ea350dad8942-track-group-permissions.md).
