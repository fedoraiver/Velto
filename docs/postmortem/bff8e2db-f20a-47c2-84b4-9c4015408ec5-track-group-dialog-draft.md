# The track group dialog fails to compile when retrieving a draft

English | [中文](bff8e2db-f20a-47c2-84b4-9c4015408ec5-track-group-dialog-draft.zh.md)

## Trigger and cause

The first UI test build stopped with Rust error `E0277` at `remove_temp::<Draft>`. The locked egui 0.36.2 version requires `Default` when taking a value from temporary storage. The dialog only implemented construction from a real track and revision.

## Fix

Derive `Default` for the [dialog draft](../../ui/src/arrangement/track_groups.rs). Opening the editor still uses `Draft::new` with the current selection. Missing or stale drafts never produce an edit. The headless helper also clears unused texture changes as described in [an egui input test aborts after its assertions](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md). This was a preventive change here.

## Checks and limits

The second offline test build succeeded. All three [dialog tests](../../ui/src/arrangement/track_groups/tests.rs) passed, including applying a local draft and discarding it after a revision change. The [header menu test](../../ui/src/arrangement/track_groups/header_tests.rs) also passed for pause, resume and ungroup. No native window or graphics backend was started.

## Separation menu target

The same `E0277` stopped the first offline UI test build for the [separation menu](../../ui/src/media/separation.rs). Its target includes a real beat range. Both sides now store and take `Option<Target>`, so an empty slot cannot invent a placement. Before opening the panel, check the file, project, revision, active clip UID, bounds and eligibility. The [menu regression](../../ui/src/media/separation/tests.rs) covers absent, stale and frozen targets and consumes a valid choice once. The headless click helper also clears texture updates before inspecting shapes. The offline test build then succeeded on macOS arm64. The menu regression and the headless scope and path check both passed. Native menus remain unverified.
