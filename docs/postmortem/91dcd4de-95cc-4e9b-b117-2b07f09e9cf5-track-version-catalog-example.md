# The command catalog test used an invalid track version action

English | [中文](91dcd4de-95cc-4e9b-b117-2b07f09e9cf5-track-version-catalog-example.zh.md)

## Trigger and cause

After track versions joined the command catalog, [`every_schema_dispatches`](../../engine/src/api.rs) failed to decode `edit_track_version`. The fixture chose the placeholder string `value` for `action` because its string fallback only looks for choices in a top-level `enum`. [TrackVersionAction](../../protocol/src/track_versions.rs) accepts only `create`, `duplicate`, `activate`, `rename` and `delete`.

## Correction

The test supplies `track` as `keys` and `action` as `create` with the name `Alternate`. [Creating a version](../../engine/src/edit/track_versions.rs) needs a name even though other actions can omit it. The public schema and command handler are unchanged.

## Verification

After the original macOS engine rebuild, `api::tests::every_schema_dispatches` decoded the catalog examples and `api::tests::catalog_describes_network_edits_and_requires_explicit_tag_deletion` also passed. These tests inspect schemas and deserialize requests. The [track version session tests](../../engine/src/session/track_versions/tests.rs) separately exercised creation, history and reopening with temporary projects. At `55451fdd`, both catalog tests and five selected session tests from `session::track_versions::tests` passed on Windows x64 and macOS arm64. That run excluded the embedded media preparation test. Live clients remain unverified.
