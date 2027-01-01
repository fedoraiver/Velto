# Copying a frozen track must rebind every placement

English | [中文](cb4ea96a-154c-448b-b039-ca72391aa4a5-frozen-media-copy-bindings.zh.md)

## Trigger and cause

A track may contain an active print, frozen MIDI and media placements, and a saved alternative. The [track copy](../../engine/src/edit.rs) allocated new placement IDs. The [binding pass](../../engine/src/edit/track_versions/bindings.rs) counted every retained placement but skipped the `frozen_media_clip` row when mapping old IDs to the copy. Its completeness check would reject the duplicate with "Missing placements on the duplicated track."

## Correction

Read both kinds of frozen row in the binding pass. Use the media field layout for a frozen region so its copied gain curve targets the new UID. The [reader](../../engine/src/format.rs) reserves the version option for unfrozen rows. A frozen original stays with the print until thaw.

## Verification and limits

The [synthetic copy test](../../engine/src/edit/track_versions/tests.rs) `track_versions_copy_rebinds_frozen_media_alongside_an_inactive_version` passed on macOS arm64. It checks the print, the two frozen rows, the saved alternative, the copied source and curve target, and rejection of a version on a frozen region. It parses text only. Playback and real media were outside the check.

See also [Frozen media still owns its ARA references](112427a5-4a18-48fa-9524-e122f48e5f10-frozen-media-ara-references.md).
