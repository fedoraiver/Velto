# An inactive track version still owns its placements

English | [中文](10d50927-9099-406d-b8cc-1c06e0ce5b74-inactive-version-references.zh.md)

## Trigger and cause

Switch to an empty version on a track whose clips are the only users of a pattern, linked media, an ARA archive or a note-bound curve. A scan of active clips loses those users. That can make a valid curve fail to resolve, let a media edit miss an ARA binding or make cleanup treat a live resource as unused. Using the same expanded search for editing would allow stale selections to change hidden placements.

## Fix

The [parser](../../engine/src/format/track_versions.rs) partitions validated placements before checking the active freeze layout. [Track enumeration](../../protocol/src/lib.rs) includes current, frozen and inactive placements for identity, [resource retention](../../engine/src/resource_pool.rs) and access checks. [Curve validation](../../protocol/src/curves.rs) resolves stored targets across versions. [Version checks](../../protocol/src/track_versions.rs) reject edits to inactive bindings. Selection and playback still use the current clips. See [distinguishing frozen references](ba52146a-f6fa-408c-aae8-ddad4f131506-frozen-reference-flag.md) for the separate resource flag check.

[Copy and deletion](../../engine/src/edit/track_versions/bindings.rs) map placement UIDs before redirecting internal curve links and reject removal of a driver still in use. An ARA copy shares the archive but has an independent modification ID. See [connection-scoped version focus](./d2b7a7f1-7b9f-40d5-8f06-1f96a9476b89-track-version-focus.md) for the separate selection issue.

## Verification and limits

The [edit regressions](../../engine/src/edit/track_versions/tests.rs) cover moved UIDs, forward links, copies and deletion. The [linked package fixture](../../engine/src/session/track_versions/tests.rs) uses an absent external source and opaque archive bytes. It checks resource users, the link manifest and bindings after reopening. All eight edit cases and the linked package case passed, including checks that stale selections and curve edits fail. Audio preparation, real ARA processing and cross-platform combinations remain unverified.
