# Frozen media still owns its ARA references

English | [中文](112427a5-4a18-48fa-9524-e122f48e5f10-frozen-media-ara-references.zh.md)

## Trigger and cause

A [track freeze](../hosted-freeze.md) may retain media with a bypassed ARA binding. The original placement moves out of the active list. The single-source delete and relink checks looked only at active placements. The track copy code also recognized only `media_clip` when allocating a new ARA modification ID. A frozen copy could reuse the original modification, and the checks could miss a retained source.

## Correction

[Media edits](../../engine/src/edit/media.rs) inspect all retained placements. [Track duplication](../../engine/src/edit.rs) and [UID removal](../../engine/src/edit/clips.rs) recognize `frozen_media_clip`. The duplicate keeps its source, archive digest and bypass setting and receives a separate modification ID. [Resource accounting](../../engine/src/resource_pool.rs) retains the archive and marks only the frozen range. Playback and ordinary clip selection continue to use active placements.

## Verification and limits

The [ARA metadata test](../../engine/src/edit/ara/tests.rs) checks the source and archive, distinct modification IDs, bypass, deletion, relinking and exclusion from active placement lookup. The [history test](../../engine/src/session/changes/tests.rs) requires global undo for a frozen media change in either direction. The [merge test](../../engine/src/session/merge/objects.rs) checks that a retained placement cannot become the active edit target.

All three tests passed with synthetic project text on macOS arm64. They did not load an ARA extension, read an archive or process media.

Related case · [An enabled plug-in prevented a freeze from committing](c2e0d433-27bd-4349-a9a8-f6bf9af28c3b-hosted-freeze-bypass.md)
