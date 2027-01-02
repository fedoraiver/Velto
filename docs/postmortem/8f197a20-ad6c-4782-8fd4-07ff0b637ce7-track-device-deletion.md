# Deleting a track left its plug-in declarations behind

English | [中文](8f197a20-ad6c-4782-8fd4-07ff0b637ce7-track-device-deletion.zh.md)

## Trigger and cause

After a plug-in failed to start, deleting its track returned `Unknown plugin insert. Move or remove its device first.` The failure was reproduced before the fix with Analog Lab V on Windows and Splice INSTRUMENT on macOS. Removing the device first allowed the track deletion to proceed.

The [track editor](../../engine/src/edit.rs) removed the insert inside the track block. The top-level `plugin_device` still referred to that insert, so the [parser](../../engine/src/format.rs) rejected the candidate. The line number identified the orphaned declaration. The host did not need to be running. The [save guard](../../engine/src/session/plugin_history/devices.rs) also rejected changes to device placements during ordinary source edits.

## Fix

Use the instance IDs on the track to [remove device declarations](../../engine/src/edit/plugin_devices.rs), managed display comments, state references, instrument keys and owner-only parts. Resolve [curve targets](../../engine/src/edit/track_versions/bindings.rs) against the original project. Keep shared sources, unrelated network declarations and other tracks' devices even when slot names or snapshot bytes match. Incoming routes, parts on other tracks and surviving curves linked to a deleted driver block the edit.

The [session](../../engine/src/session.rs) and [transactions](../../engine/src/transaction.rs) allow only the device removals implied by typed track deletions. Check retained placements and state references and [verify removed snapshots](../../engine/src/session/plugin_history.rs) before committing one undo step. Raw source writes keep their existing restrictions. [Scripts](../../engine/src/automation/mod.rs) need `plugins.write` to delete a track with devices.

## Verification and limits

Static review traced both rejection paths. The [session regressions](../../engine/src/session/plugin_history/tests.rs) cover an unloaded VST3, preview, state drift, sidechains, shared snapshots, undo, redo and reopening. The [draft regression](../../engine/src/session/managed/last_client_tests.rs) checks undo after reopening a retained draft. [Text tests](../../engine/src/edit.rs) and the [network test](../../engine/src/edit/network/tests.rs) compare complete documents. Compilation, execution of these tests and a repeat of both native failures after the fix remain pending.

Related cases cover [quoted slashes in deleted tracks](1e965ab9-0fe6-40fb-aead-7fa92a31e0e0-track-deletion-quoted-slashes.md) and [network declarations inside a VCA](dbf5354b-1d28-48cf-beaa-77d2b5c625ff-vca-network-marker.md).
