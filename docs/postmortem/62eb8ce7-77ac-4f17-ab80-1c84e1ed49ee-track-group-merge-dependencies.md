# A track group preview can miss a changed member

English | [中文](62eb8ce7-77ac-4f17-ab80-1c84e1ed49ee-track-group-merge-dependencies.zh.md)

## Trigger and cause

Preview enabling solo on A, mute its linked peer B separately, then confirm the preview. Replaying the request would clear a mute the preview never saw. A similar problem occurs when a peer’s starting gain or pan changes before a relative move. The ordinary merge comparison could skip those rows on unnamed tracks. The managed comparison followed explicit targets and missed the peer’s controls.

## Fix

[Dependency collection](../../engine/src/session/merge/dependencies.rs) visits each active group and requested field once. Include relative targets in ordinary track comparisons. In [managed comparisons](../../engine/src/session/merge/objects.rs), include the member track for color, the relevant parameter for relative moves and both switch rows for either switch. Check [current permissions](cafbb9c9-0358-4668-acff-ea350dad8942-track-group-permissions.md) again when confirming.

## Checks and limits

The [merge regression](../../engine/src/session/merge/tests.rs) passed for gain, pan, color, both implicit switch clears and a change to the pause state. Paused peers and local automation points stayed independent. The [managed replay test](../../engine/src/session/participants/track_groups.rs) returned `conflict` for a newly muted peer and `denied` for a newly added member outside the grant. Neither rejection changed the temporary file, document or history. The tests interleaved commands locally and did not exercise concurrent network clients.
