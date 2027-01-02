# Deleting a track left its plug-in declarations behind

English | [中文](8f197a20-ad6c-4782-8fd4-07ff0b637ce7-track-device-deletion.zh.md)

## Trigger and cause

After a plug-in failed to start, deleting its track returned `Unknown plugin insert. Move or remove its device first.` The failure was reproduced before the fix with Analog Lab V on Windows and Splice INSTRUMENT on macOS. Removing the device first allowed the track deletion to proceed.

The [track editor](../../engine/src/edit.rs) removed the insert inside the track block. The top-level `plugin_device` still referred to that insert, so the [parser](../../engine/src/format.rs) rejected the candidate. The line number identified the orphaned declaration. The host did not need to be running. The [save guard](../../engine/src/session/plugin_history/devices.rs) also rejected changes to device placements during ordinary source edits.

## Fix

Use the instance IDs on the track to [remove device declarations](../../engine/src/edit/plugin_devices.rs), managed display comments, state references, instrument keys and owner-only parts. Resolve [curve targets](../../engine/src/edit/track_versions/bindings.rs) against the original project. Keep shared sources, unrelated network declarations and other tracks' devices even when slot names or snapshot bytes match. Incoming routes, parts on other tracks and surviving curves linked to a deleted driver block the edit.

The [session](../../engine/src/session.rs) and [transactions](../../engine/src/transaction.rs) allow only the device removals implied by typed track deletions. Check retained placements and state references and [verify removed snapshots](../../engine/src/session/plugin_history.rs) before committing one undo step. Raw source writes keep their existing restrictions. [Scripts](../../engine/src/automation/mod.rs) need `plugins.write` to delete a track with devices.

## Verification and limits

All eight engine checks for track deletion passed on macOS at `7174a281`. The [session regressions](../../engine/src/session/plugin_history/tests.rs) cover an unloaded VST3, preview, state drift, sidechains, shared snapshots, undo, redo and reopening. The [draft regression](../../engine/src/session/managed/last_client_tests.rs) checks undo after reopening a retained draft. [Text tests](../../engine/src/edit.rs) and the [network test](../../engine/src/edit/network/tests.rs) compare complete documents.

At `bd04a3b6`, both platforms passed the same sequence. The track was deleted with its device still in place, then restored with one undo and deleted again with redo. Each step was saved separately. Reopening copies of the three `.veltopack` files without any other workspace files showed 0, 1 and 0 devices respectively.

- **Windows.** Loading Analog Lab V in a project copy with the older VST3 bridge reproduced the bus configuration rejection. The first save added a project ID. Repeating the comparison with a stable ID confirmed that one undo restored the exact source from before deletion.
- **macOS.** An earlier attempt to start the host had been denied permission. The MCP check placed Splice INSTRUMENT using its static identity and left it unloaded.

These checks verify project edits and persistence. Successful native loading and audio processing remain unverified.

Related cases cover [quoted slashes in deleted tracks](1e965ab9-0fe6-40fb-aead-7fa92a31e0e0-track-deletion-quoted-slashes.md) and [network declarations inside a VCA](dbf5354b-1d28-48cf-beaa-77d2b5c625ff-vca-network-marker.md).

Compiling the test targets on macOS also exposed E0433 in the benchmark example. That example nests the edit module inside another module. The binding removal helper now names its enclosing edit module through two parent modules so both entry points keep the same visibility. Check the example with Cargo without running the benchmark.
