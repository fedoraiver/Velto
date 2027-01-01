# A replacement track can inherit a saved mix

English | [中文](d0b51067-10d6-40e1-a144-6ba3f2b7fd49-mix-snapshot-track-identity.zh.md)

## Trigger and cause

Save a [mix snapshot](../mix-snapshots.md) for two tracks, delete the second, then duplicate the first. The [track allocator](../../engine/src/edit.rs) can reuse the deleted track's ID. Matching only that ID would apply the old balance to the copy. Copying a captured track's entire block would also duplicate its `mix_uid`, making the project invalid.

We found this risk during integration. The separate [recreated track grant problem](28109ca9-ff95-45dd-8a18-e7edbebc588f-recreated-track-grant.md) concerns access to a new track. An old mix must remain inspectable even when access and track membership change.

## Correction

[Capture](../../engine/src/edit/mix_snapshots.rs) reserves UIDs from live tracks and every saved row, including missing tracks. It assigns new UIDs in project order so a preview and a commit against the same source agree. Duplicating a track clears the UID. [Removing an otherwise empty network node](../../engine/src/edit/network/write.rs) can discard its identity row without discarding user controls.

[Comparison](../../protocol/src/mix_snapshots.rs) checks each track ID and UID together. Recall validates all rows before changing any controls. A mismatch blocks the entire edit while leaving the snapshot available for inspection or deletion. The [parser](../../engine/src/format/mix_snapshots.rs) rejects duplicate live UIDs but accepts stale references.

## Verification and limits

The [engine tests](../../engine/src/session/mix_snapshots/tests.rs) passed on Apple silicon with synthetic text and temporary storage. `removed_or_recreated_track_blocks_the_entire_recall` checked the missing track, a copy with the reused ID and its first capture. In all three cases the source, revision, undo depth and disk contents stayed unchanged. `preview_switch_and_undo_preserve_unselected_tracks_and_automation` checked preview parity, reorder, rename, one-step undo and redo after a no-op. No live audio, installed plug-in or user project was exercised.

See also [snapshot identity and history permissions](aade1e97-7b82-44f2-aeea-980f99535e77-mix-snapshot-history-scope.md).
