# An inactive MIDI clip can appear as a frozen reference

English | [中文](ba52146a-f6fa-408c-aae8-ddad4f131506-frozen-reference-flag.zh.md)

## Trigger and cause

List the resources of a track with a current media clip, a frozen MIDI clip and an inactive MIDI clip. Both MIDI clips could receive `frozen: true`. [Retaining inactive references](10d50927-9099-406d-b8cc-1c06e0ce5b74-inactive-version-references.md) made the third group visible to the resource list. The previous flag test assumed that every MIDI clip on a frozen track belonged to its frozen arrangement.

## Fix

[Track enumeration](../../protocol/src/lib.rs) visits current, frozen and inactive clips in that order. The [resource list](../../engine/src/resource_pool.rs) sets the flag only for indices in `clips.len()..clips.len() + frozen_clips.len()`. All three groups still contribute references.

## Verification and limits

The [metadata test](../../engine/src/session/track_versions/tests.rs) uses two references to one pattern and one reference to a missing media file. It checks all three placement UIDs, reference counts and flags. The exact test `track_versions_only_frozen_placements_have_frozen_resource_references` passed. Freeze rendering and audio processing remain unverified.
