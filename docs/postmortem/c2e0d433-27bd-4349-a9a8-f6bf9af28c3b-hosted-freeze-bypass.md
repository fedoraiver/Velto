# An enabled plug-in prevented a freeze from committing

English | [中文](c2e0d433-27bd-4349-a9a8-f6bf9af28c3b-hosted-freeze-bypass.zh.md)

## Trigger and cause

The [hosted freeze](../hosted-freeze.md) preview accepted a track with an enabled insert. The write then failed with `Use edit_plugin_device to change a plugin device or its state.` Thawing the equivalent saved text failed at the same check. The package regression used an already bypassed device, so its effective switch never changed.

The [parser](../../engine/src/format.rs) forces effective bypass while the rendered placement is active. The source still says `on`. The [device guard](../../engine/src/session/plugin_history/devices.rs) compared the whole parsed device, including effective bypass. That rejected a valid transition. Ignoring that field everywhere would also let a text edit change the stored switch while it was masked.

## Correction

For a [freeze, thaw or replay of that history step](../../engine/src/session.rs), check the state index and reverse the placement changes in memory. Thaw keeps the media declaration. Reversing a freeze also accounts for the one new package declaration with the matching ID and path. The remaining text must match byte for byte, including every device, slot, state and unrelated track. Ordinary edits still pass the device guard and must preserve masked switches.

## Verification and limits

The [terminal-result regressions](../../engine/src/exports/freeze_tests.rs) supply inert member bytes and an empty metadata object for an enabled chain. They exercise commit, rejected device and state edits, global undo and redo, reopening, thaw, revoked authority and rollback after another writer replaces the package. The [permission regression](../../engine/src/automation/events/tests.rs) checks that the original grant generation and requested plug-in capability survive until completion.

These regressions passed on macOS arm64 with synthetic metadata and passive sessions. They did not launch a host, display an approval prompt, decode media or exercise Windows publication.

Related cases · [A frozen track has no prepared media](68547ab5-bba6-458e-9665-5e123cfa0d9c-unprepared-track-freeze.md) · [Freeze before the fader](13c311a5-97b3-4ba9-9bb4-c9290fe4119c-freeze-before-fader.md) · [Retain inactive ARA references](112427a5-4a18-48fa-9524-e122f48e5f10-frozen-media-ara-references.md)
