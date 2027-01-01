# Linked tracks can overwrite a macro target in the same edit

English | [中文](c09da870-6d8e-4e3b-8a81-f31d61968af8-linked-macro-targets.zh.md)

## Trigger and cause

Start two gain-linked tracks at −12 and 0 dB. Bind both to the same range and request −18 dB. The first move produces −18 and −6 dB. Moving the second track to −18 dB then leaves the first at −30 dB. Both moves are legal [relative adjustments](../../engine/src/edit/track_groups/mix.rs), but one macro position promises both mapped values simultaneously. Testing only the individual ranges misses the discrepancy.

## Fix

The [macro transaction](../../engine/src/session/parameter_macros.rs) stages the project edits in order and compares the resulting mix values at track precision with the requested values before staging a plug-in write. Reject the whole edit if a later move or switch invalidates a target. Bind one member to retain the group's relative levels. Ordinary ordered transactions keep their existing behavior.

[Managed permission checks](../../engine/src/session/participants/access.rs) resolve each mapped value as a base parameter write. This includes linked members and [implicit solo changes](cafbb9c9-0358-4668-acff-ea350dad8942-track-group-permissions.md). A reversed mute can turn on at a low macro position.

## Checks and limits

The [linked target test](../../engine/src/session/parameter_macros/tests.rs) checks that a conflict leaves the source, history and an in-memory adapter unchanged. Unbinding the second track allows one edit and one undo. The [scope test](../../engine/src/session/participants/tests.rs) covers direct writes, previews and transactions with partial and complete group access.

Both checks passed on macOS arm64 with synthetic projects. This run did not exercise live collaboration, playback or the Windows client.
