# A rejected VST2 layout hides the processor identity

English | [中文](2efaac68-6c22-4f17-b527-6b6a7f52faff-vst2-layout-identity.zh.md)

## Evidence and cause

Of 31 reported failures, 22 VST2 modules failed the old channel layout check and five were rejected as instruments with audio inputs. The [VST2 probe](../../engine/src/plugins/host/vst2/mod.rs) read the identity but required a successful host role check to return it. The cache retained just an error. Retrying with a longer deadline cannot change the host limits.

The old entry for `MUtility.dll` does not establish which count or pairing rule caused the refusal. The entry for `Ample Ethno U.dll` identifies an instrument with audio inputs. Neither report gives the actual input or output counts. The reported VST3 scans succeeded, but startup and audio output remain unverified.

## Original correction

The probe began reporting a validated identity and signed input and output channel counts before checking eligibility. At the time, the [layout check](../../engine/src/plugins/diagnostics.rs) accepted zero or two input channels and one to sixteen stereo output pairs. Instruments required MIDI input and could have no audio inputs. The host rechecked the live configuration after restoring state.

[Catalog and cache handling](../../engine/src/plugins/mod.rs) keeps the failure and display identity together. A failed class cannot displace a usable duplicate. [New placements](../../engine/src/session/plugin_history/devices.rs) reject a known unsupported VST2 pin, and [host lookup](../../engine/src/plugins/host/mod.rs) excludes modules with errors. Existing instances, undo and unpinned placeholders remain available. Legacy records cannot supply the lost identity or counts without a new authorized scan.

## Original verification

[Metadata tests](../../engine/src/plugins/tests/scan_reports.rs) covered malformed counts, stereo boundaries, instruments with inputs, cache reload, duplicate precedence and a rejected project edit. [Host lookup tests](../../engine/src/plugins/host/tests.rs) checked that an identity with an error could not resolve a pin. Targeted formatting and whitespace checks passed. The integrated scan report and host lookup tests passed under the original limits. No native module or audio device was used.

## Expanded requirements for VST2 layouts

The [current host](../plugin-host.md) supports mono and odd channel counts, sidechains and instruments with audio inputs. Keep the declaration, the active routing and the last scan result separate.

- **Declaration and role.** [`DeclaredIo::vst2_buses`](../../protocol/src/plugins.rs) accepts 0–8 input channels and 1–32 output channels. It divides each count by two and rounds up, returning `None` for any out-of-range count. `layout_error` checks counts only. The [native host](../../engine/src/plugins/host/vst2/mod.rs) checks the role, MIDI capability, replacing callback and parameter access separately. An explicit MIDI refusal disqualifies an instrument. An unknown reply requires a synth flag, synth category or MIDI request from the plug-in. An instrument still needs the first insert. Only an instrument with audio inputs can receive media and routed audio there.
- **Routing and recovery.** [VST2 processing](../../engine/src/plugins/host/vst2/process.rs) pairs consecutive channels, averages L and R for a single input, duplicates a single output and zeroes disconnected inputs. The [graph](../../engine/src/audio/graph/hosted.rs) aligns notes with the first insert’s audio input. Seven and eight inputs both occupy four buses. [IPC 14](../../engine/src/plugins/host/ipc.rs) therefore carries the exact `declared_io` alongside `audio_inputs` and `audio_outputs`. A change of channel count or instrument role invalidates a status update or [restart](../../engine/src/plugins/host/recovery.rs) even if the bus counts match.
- **Cached failures.** The two old errors identify previous refusals only. Keep missing declarations unknown. [Revalidate](../../ui/src/plugins/scan.rs) requests an explicit scan pinned to the module ID and fingerprint. Reading the cache never runs the module or clears its error. A [linked format suggestion](../../ui/src/plugins/placement/products.rs) requires a positive host preflight and leaves the selected device unchanged.

## Verification of the expanded limits

Static review traced the channel mapping, role checks, worker status, routing and revalidation paths. The integrated tests below passed with simulated declarations, routing graphs and catalog entries.

- Use `vst2::layout::tests` for invalid counts, missing callbacks, MIDI refusal and unpaired channels. Check disconnected pins in the [callback tests](../../engine/src/plugins/host/vst2/callback.rs) and missing declarations or unavailable buses in the [IPC tests](../../engine/src/plugins/host/ipc/tests.rs). Check that [recovery](../../engine/src/plugins/host/tests.rs) rejects a changed role or a different declaration with the same bus counts.
- Check first-slot restrictions, media and silent fallback with the [host plan](../../engine/src/plugins/host/plan.rs). Check sparse connections, invalid bus indices and cycles in [routing](../../protocol/src/routing.rs).
- Check that [cached refusals](../../ui/src/plugins/scan/tests.rs) stay blocked until an explicit scan succeeds and [format suggestions](../../ui/src/plugins/placement/products/tests.rs) disappear when host availability is unknown.

No new scan, native launch, audio processing or export was performed. The two DLLs’ declarations and compatibility remain unknown.

See also [Missing scan stages on timeout](4a4aa743-7c35-410b-953a-637a0525d361-native-scan-deadlines.md).

## Wider VST2 layouts

The reported bx_glue declaration (16 inputs, 8 outputs) and UVI Player declaration (0 inputs, 34 outputs) exceeded opposite ends of the old 8/32 channel limit. The requirement now covers 0–16 input and 1–34 output pins. The last output pair is auxiliary bus 16 or part output 17. The maximum of 16 distinct MIDI channels still applies.

The [routing rules](../../protocol/src/routing.rs) and [send editor](../../engine/src/edit/routing.rs) share input parsing. Previously the latter accepted only three literal suffixes. The [worker](../../engine/src/plugins/host/vst2/process.rs) preallocates independent planes and zeros disconnected inputs. [Private IPC 17](../../engine/src/plugins/host/shared.rs) carries seven sidechains and sixteen auxiliary returns. The last return follows the unchanged VST3 ABI 7 block. The VST3 and CLAP limits remain separate. [Old rejection records](../../engine/src/plugins/diagnostics.rs) retain the processor identity and error until the user explicitly requests [revalidation](../../ui/src/plugins/scan.rs).

The previous code rejected output pin 33 and tap 16 in the new tests. After the protocol change, a command test exposed the separate sidechain suffix check. The integrated run passed 4 protocol, 31 engine and 63 desktop checks, including unrelated mute and solo regressions. [Simulated declarations](../../engine/src/plugins/host/vst2/layout.rs), [IPC metadata](../../engine/src/plugins/host/ipc/tests.rs), [routing edits](../../engine/src/edit/routing_tests.rs) and [simulated settings input](../../ui/src/plugins/scan/tests.rs) covered both reported layouts, invalid and odd counts, sparse masks, undo and explicit retries. No real plug-in, scan, audio processing, device or rendering was tested. The two installed products still need independent verification.
