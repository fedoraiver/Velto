# ARA clip documents on Apple silicon

English | [中文](macos-ara.zh.md)

**This build disables ARA.** The [host](../engine/src/plugins/host/ara.rs) and worker share the [VST3 editor check](../engine/src/plugins/host/mod.rs). A headless ABI 9 bridge can expose the same editor symbols, so `macos_editor_ready()` returns `false`. The [Cocoa editors](macos-plugin-editor.md) for CLAP and VST2 cannot enable ARA. VST3 view integration and local consent still need verification.

## What the desktop shows

Open **ARA editor…** from a compatible media clip to see its status. When a prerequisite is missing, `list_ara_editors` returns a reason and an empty candidate list. The [clip panel](../ui/src/wrapper/ara/controls.rs) still lets you bypass an existing binding or confirm its removal. Bypass keeps saved edits. Removal detaches them from this placement. Both use the existing project history.

When available, the picker uses the current VST3 catalog. A candidate marked **ARA unverified** still needs a successful factory and role check. The first open identifies the module and class. Subsequent opens use the clip UID and the saved binding. A changed binary fails the fingerprint check.

## Prerequisites and consent

The [bridge check](../engine/src/plugins/host/bridge.rs) inspects the arm64 image of `velto_vst3.dylib` beside the engine without loading it. The same image must directly export the API, ABI 9 marker, editor window and scale functions, plus `velto_vst3_ara_probe_v1`, `velto_vst3_ara_create_v1` and `velto_vst3_ara_archive_v1`. The [optional bridge build](../engine/src/plugins/host/native/CMakeLists.txt) requires the VST3 SDK and ARA 2 headers. An ordinary bridge can provide the editor symbols even if it cannot open a view.

Only approve trusted code. A worker runs with your macOS account privileges. A single execution approval grants access to a read-only copy of the **entire source**, including material outside the clip. Opening a view requires a separate local decision. A catalog entry, project text or ordinary insert approval grants neither permission. The [session](../engine/src/session/ara/open.rs) checks the project, revision, source and target again before publishing a new binding.

## Source, saved state and playback

The [source handoff](../engine/src/audio/media/ara/macos.rs) opens a separate read-only descriptor and removes the temporary name before writing data. The parent lets one child accept the source once. The child checks its process ID, descriptor, file identity, layout and index before accepting the source. It checks the requested blocks on each read. The limits of 8 GiB and 256 snapshot files apply across all workers, including those starting up or shutting down.

**Save ARA edits** stores one immutable [document](../engine/src/session/ara/document.rs) of up to 64 MiB. The `VELTARA1` envelope keeps the ARA archive and the VST3 component and controller streams distinct. Restore checks the source and companion identities, lengths and digests. The bridge binds the document before applying the companion state. A copied placement can use a new modification ID with the same saved source.

Without an approved worker, Velto cannot preview an enabled ARA clip and omits its dry signal. [Offline export](../engine/src/audio/ara/offline.rs) requires a saved document for an audible ARA clip and allows one such clip per output. On every attempt, including retries, Velto checks the stem, frame range and frozen inputs and asks you to approve execution again. The offline worker accepts no editor or save requests.

## Verification limits

Synthetic file, protocol, project and headless panel tests cover the refusal path, descriptor transfer, archive checks and routing decisions. See [Keeping ARA candidates consistent with launch availability](postmortem/c5d7c8b4-d3d2-4d61-9759-e7483880417a-ara-candidate-availability.md). SDK compilation, actual plug-in binding, native dialogs and views, playback and offline rendering remain unverified.
