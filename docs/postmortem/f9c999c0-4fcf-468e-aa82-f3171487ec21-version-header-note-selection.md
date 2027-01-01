# A version request can clear selected notes before it succeeds

English | [中文](f9c999c0-4fcf-468e-aa82-f3171487ec21-version-header-note-selection.zh.md)

## Trigger and cause

Select notes in Piano roll and request a version copy from the track header. The common header handler cleared the selection as soon as it produced a command. The context menu could clear it even earlier, on opening. If the engine rejected the request, the original clip remained active with no selected notes. Even a successful switch left no selection to remember.

## Fix

[Arrangement](../../ui/src/arrangement.rs) keeps the current notes while the version menu is open on that track and when it issues `edit_track_version`. [Version selection](../../ui/src/arrangement/track_versions/selection.rs) observes the next document and stores the old selection only when the active version changes. Restoring a selection requires the same document, track, version and placement UID. [Piano roll](../../ui/src/arrangement/piano.rs) resolves the surviving occurrence IDs against the new order.

The engine handles [which connection owns clip focus](d2b7a7f1-7b9f-40d5-8f06-1f96a9476b89-track-version-focus.md) separately. See also [cancelling a track drag](c1820081-ff03-4365-a2b6-921653909a57-track-drag-selection.md).

## Verification and limits

The [header simulation](../../ui/src/arrangement/track_versions/header_tests.rs) issues one copy request, leaves the snapshot unchanged and opens the track menu. The [selection tests](../../ui/src/arrangement/track_versions/tests.rs) cover a stale release, reordered notes, a replacement note at an old index and switching documents. All three headless tests passed. Native pointer input remains unverified.
