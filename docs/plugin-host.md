# Hosting VST3 and CLAP in Velto

English | [中文](plugin-host.zh.md)

Velto uses [Steinberg VST3 SDK 3.8.1](https://steinbergmedia.github.io/vst3_dev_portal/pages/Versions/Version%2B3.8.1.html) behind a small C ABI inside a Windows x64 Rust worker. The optional VST3 bridge uses C ABI 6. Private worker protocol 9 checks the shared memory size before opening the mapping and supports [mapped parameter reads and staged edits](adapters.md). The built-in [CLAP host](../engine/src/plugins/host/clap/mod.rs) uses the [CLAP 1.x C ABI](https://github.com/free-audio/clap/blob/main/include/clap/plugin.h) directly. Real plugins, audio and exports remain unverified.

## Start and stop a native chain

For VST3 the [Windows x64 worker](../engine/src/plugins/host/mod.rs) supports up to 16 stereo output buses and four stereo input buses. Bus 0 is the main path in each direction. An instrument with no audio input needs an event input. The worker sends notes on the first event bus. Use [discovery](plugin-discovery.md) and [place a device](plugin-history.md) with an exact fingerprint. Keep the device enabled. Start the engine with the desired sample rate or select it in audio settings. Before a device opens the worker uses the selected rate, defaulting to 48000 Hz. A different actual rate requires stopping and restarting the host.

Adding or replacing a plug-in from a track header, Mixer, Browser or Inspector starts that instance in isolation. Velto opens the editor as soon as the host reports a supported view. Both options are on by default in **Settings → Plug-ins**. Turn off automatic opening to keep the host running without showing a window. Turn off automatic startup to make both steps manual. These preferences are independent of project history. Undoing the edit removes the placement and cancels a pending open. Opening a project, restoring a layout or receiving a device edit from another client never starts a new instance by itself.

Double-click a placed device to start it if necessary, open its editor or focus the existing window. If the plug-in has no supported view, use its parameters in the Inspector. Closing a window leaves the device running. After a fault, inspect the failed group before restarting it.

In **Inspector → Plug-in devices**, find the device on its track. Choose **Start chain…** to include adjacent enabled devices without a host, or **Start isolated…** for this instance alone. The Inspector shows startup progress, errors and failed groups. **Stop group** targets the displayed generation and stops every instance in that group. For a failed group it clears the fallback. Opening the Inspector or restoring a layout never requests a launch.

From the CLI, send each request separately. Replace the sample revision, instance and generation with current values. Start, stop and restart are session operations outside project history. The last two examples are alternatives for a failed generation.

```json
{"op":"list_plugin_hosts"}
{"op":"control_plugin_host","revision":42,"action":"start","instance":"fx","isolated":false}
{"op":"control_plugin_host","revision":42,"action":"stop","instance":"fx","generation":7}
{"op":"control_plugin_host","revision":42,"action":"restart","instance":"fx","generation":7}
```

- The desktop launched by the engine trusts local plug-ins by default. Its verified connection can discover, scan, start, restart and open editors without a Velto confirmation dialog, including after a restart. A separately connected GUI or CLI still needs local confirmation for native launches. A client label cannot establish desktop identity. Native code runs with your account privileges. Worker isolation limits crash propagation and provides no sandbox. System permissions and vendor licensing still apply. Discovery, source text, history, scripts and layouts cannot authorize execution. MCP can read status. Host control is excluded from scripts, transactions and previews.
- Poll `list_plugin_hosts` until `busy` is false. Check `formats.vst3` and `formats.clap` separately. Refresh after repairing the bridge. `format_diagnostics.vst3` reports a missing file, incompatible architecture or missing ABI exports before loading code. `error_kind` distinguishes a refused request from a startup or host failure. See `error` for details. `available` means at least one format is available. `hosts` reports each track, generation, sample rate, latency in frames, misses and instances. Each instance has `instance`, `format`, `plugin_id`, `class_id`, `editor_supported`, `module_id`, `fingerprint`, native `latency_frames`, `instrument`, `editor_open`, `editor_focused` and `text_input`. Only open views on the current generation. Closing the editor leaves its host running. The public response contains no keyboard events or native handles. Look under `inactive` for enabled instances with no processing worker. In the Inspector, expand **Parameters** and search by title or ParamID. The normalized startup value is read-only. Use the curve editor for automation.
- The default group covers the selected device and adjacent enabled, unhosted devices. Start a middle slot with `isolated: true` first to split a chain. An instrument must occupy the first slot of a source track. An insert with a sidechain or an auxiliary output runs alone. Start adjacent devices separately. Stop any member to revoke the entire group. An optional generation prevents a stale stop. Bypass, relocation, external reload and project switches invalidate affected bindings.
- Each worker adds 1024 frames to native latency in the live graph. The plan replaces the occupied insert reservations and passes through the existing routing limits. Missing output uses aligned dry signal or instrument silence. Input overflow, persistent misses, worker failure or a reported configuration change retire the worker. Check `failed` for the retained delay and `fallback` (`dry` or `silence`). Retry the same group or stop it to clear the fallback. Offline exports require separate approval. Hosting a processor grants no Warp or pitch-preservation capability.
- Install the matching `velto_vst3.dll` beside the engine. The worker rejects older bridges and incompatible block sizes. The worker restores version 1 component and optional controller streams and checks their bytes. Each instance reports `state_version` (null until saved) and `state_history`. With `notified_gestures`, an approved editor can commit [verified edits](plugin-history.md). With `unavailable`, editor changes are transient. For edits the plug-in does not report, check `can_save_state` and [save a snapshot](plugin-history.md) before closing the host.

## Use a CLAP device

Use the same [plug-in manager](plugin-discovery.md), Inspector and host controls for both formats. A mixed chain requires the VST3 bridge. A CLAP-only chain runs without it on Windows x64. The engine pins the format, exact descriptor ID, path and binary fingerprint at launch. The worker checks the binary again and verifies the created instance’s ID. A mismatch fails the group.

- **Ports.** Use an effect with one main stereo input and output and no note ports, or an instrument with one CLAP-dialect note input and one main stereo output. The worker uses 32-bit samples. Additional ports, auxiliary wiring, event outputs and per-note modulation are unsupported. Requests for a changed configuration retire the group. Start the new group explicitly.
- **Editor.** When `editor_supported` is true, choose **Open native editor…** in the Inspector for that running instance. The worker embeds the [CLAP Win32 view](https://github.com/free-audio/clap/blob/main/include/clap/ext/gui.h) in its own frame. Focus and close apply only to the same host generation. Closing ends that launch. The plug-in keeps its own keys. Use the generic parameter view if the plug-in only offers a floating window. Save state explicitly before stopping the host.
- **Parameters.** Choose **Plug-in parameter** in the curve editor. For example, `plugin:fx:clap_42` uses decimal ID 42. The [parameter extension](https://github.com/free-audio/clap/blob/main/include/clap/ext/params.h) supplies startup values and ranges. The Inspector and API use normalized values from 0 to 1. The worker converts scheduled values to plain units and truncates stepped values. Hidden and read-only parameters cannot receive automation. The engine rejects a mismatched format, unknown ID or unavailable automation.
- **State.** With `state_history: "explicit_capture"`, choose **Save plug-in state** on the running instance or send the request below from the local CLI. Use the displayed revision and generation. The worker reads the [single state stream](https://github.com/free-audio/clap/blob/main/include/clap/ext/state.h) twice under the processing gate. Matching bytes of at most 64 MiB enter [shared history](plugin-history.md) as one change. Repeating an unchanged save adds no step. Restore checks the previous state and verifies loaded bytes. A failed check preserves the project. Without a usable stream, capture and verified restart are unavailable.
- **Offline.** Each attempt needs separate approval. Velto requires [clap.render](https://github.com/free-audio/clap/blob/main/include/clap/ext/render.h) and an accepted offline mode. A missing extension, hard realtime requirement or refusal fails the attempt. VST2 and x86 are unsupported. Loader compatibility, isolation, distribution requirements and cross-architecture transport need separate evaluation.

```json
{"op":"control_plugin_host","revision":42,"action":"save_state","instance":"fx","generation":7}
```

## Route auxiliary buses and recover a failed group

Use **Inspector → Sends and inserts** on the sending track. Each send has one source and one destination. Select **Auxiliary output** to tap a placed insert before the remaining inserts and the fader. Use a track for a return or choose a sidechain on another insert. Multiple sends to one input sum there. Use the [routing commands](guide.md) to preview, commit or undo these edits.

- `list_plugin_hosts.hosts[].instances[]` reports `audio_inputs` and `audio_outputs`, including the main bus. For VST3, choose an auxiliary output from 1–15 or a sidechain input from 1–3. Each index must be less than the reported count for its direction. For example, a send with `tap` set to `drums:15` uses the sixteenth stereo output of insert `drums`. You can connect that output without connecting outputs 1–14.
- The VST3 host negotiates stereo for every reported audio bus, checks the resulting layout, and activates only the main path and connected buses. An unsupported count, index, arrangement or activation fails explicitly. Offline wiring loads nothing and awaits validation at launch.
- Changing the set of connected buses stops the affected group. Request a new launch after the edit or undo. Changing gain or reconnecting a source to the same active inlet keeps the worker. Auxiliary returns stay silent when the device is bypassed, absent or failed. Main effects retain aligned dry signal on failure. Instruments remain silent. Other groups keep their own grants.
- For a failed group, check `failed[].restartable` and choose **Restart group…** or send `restart` for one member with the displayed `generation`. The engine rechecks group membership, placement, the original module path, fingerprint, class and current checkpoint. The replacement needs a new generation, the same layout and verified state readback. A refusal, stale request, missing stream or failed handshake leaves the fallback in place. **Stop group** discards it and cancels a pending restart.
- Recovery uses the current saved component and controller, or restores and verifies the original startup snapshot when no state has been saved. A private in-memory copy keeps the first gesture undoable across restart. Initial snapshots are limited to 256 MiB per group. Unsaved changes, editor grants, key matches and processing queues do not transfer. A device without a verified checkpoint requires a deliberate stop and new start. No automatic retries run.

## Build the optional bridge

Ordinary Cargo builds require no SDK. By default, `Start-Velto.ps1` checks for a matching `velto_vst3.dll` and `VST3-SDK-LICENSE.txt` beside the Cargo-built engine. It checks the x64 image and required exports without loading the DLL. Only the worker loads it. The launcher can reuse a valid pair without the SDK. If it needs to build the bridge, it looks for the SDK in `$env:VST3_SDK` or, if unset, `target/vst3sdk`.

The launcher packages the pair with the matching programs and any supported local MSVC runtime DLLs in `target/use`. If it cannot prepare the bridge, it warns and publishes without the pair. CLAP remains available. `-UseExisting` verifies the existing package and skips bridge setup. To add or update the bridge, rerun the original command without that switch.

To build from source, use MSVC x64 and CMake 3.25 or newer. From the repository root, run the first two commands to fetch the SDK and four required submodules. The [CMake project](../engine/src/plugins/host/native/CMakeLists.txt) checks their commits. The launcher can now build the bridge automatically. For a manual build, run the remaining commands with an unused build directory and install beside the matching engine in `target/debug`.

```powershell
git clone --depth 1 --branch v3.8.1_build_84 https://github.com/steinbergmedia/vst3sdk.git target/vst3sdk
git -C target/vst3sdk submodule update --init --depth 1 base cmake pluginterfaces public.sdk
cmake -S engine/src/plugins/host/native -B target/vst3build -A x64 "-DVST3_SDK=$((Resolve-Path target/vst3sdk).Path -replace '\\','/')"
cmake --build target/vst3build --config Release --target velto_vst3 -j 1
cmake --install target/vst3build --config Release --prefix target/debug
```

The Rust [control tests](../engine/src/plugins/host/ipc/tests.rs) use a dedicated test child with the native loader and processing thread compiled out. A successful build or handshake does not establish plugin compatibility, measured deadlines, output quality or editor behavior on real displays.

## Why block boundaries decide the choice

[Graph](../engine/src/audio/graph.rs) sets `BLOCK = 128`. [Device::write and Playback::mix](../engine/src/audio.rs) can split one device callback into several chunks and split again at a loop or project end. For example, a 128-frame interval starting 96 frames before a loop wraps has **two positions**. The first 96 frames use the old position. The next 32 start at the loop head with new event offsets.

| Question | [plughost 0.7.0](https://github.com/emulette/plughost/blob/v0.7.0/README.md) | SDK 3.8.1 with a Velto worker |
| --- | --- | --- |
| Can we submit 96 then 32 directly? | A [RealtimeEndpoint](https://docs.rs/plughost/0.7.0/plughost/struct.RealtimeEndpoint.html) expects one fixed quantum per call. A different length triggers fallback and resynchronization. The synchronous block API belongs off the callback. | Yes at the interface level. [Steinberg distinguishes](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Processing.html) a fixed active maximum from each call's `numSamples`. Prepare for 128 and submit both lengths with separate contexts. |
| Who isolates the chain? | One [Chain](https://docs.rs/plughost/0.7.0/plughost/struct.Chain.html) owns one helper. Split into several chains to isolate a slot. The realtime endpoint uses [shared memory](https://github.com/emulette/plughost/blob/v0.7.0/crates/plughost-core/src/ipc/shared/realtime.rs) and falls back without waiting. | Velto must supply process supervision, mappings, deadlines and fallback. A chain can share a worker until an instance needs its own process. |
| How much delay is visible? | `start_realtime` returns native chain latency plus `latency × quantum` frames. Bursts require enough quanta of lead time. [Transport](https://docs.rs/plughost/0.7.0/plughost/struct.Transport.html) describes the start of the block. The caller handles wrapping. | Velto can schedule by continuous frame ranges, independently of how many fragments represent a callback. Every process crossing still costs time. |
| What survives failure or a timing change? | Capture `snapshot` while healthy. `recover_realtime` moves the endpoint to a fresh helper. Unsaved state can be lost. A VST3 latency notification requires an explicit resync to adopt the new delay. | Velto must restore both state streams, reject stale results and replace the compensated graph. This allows one recovery policy for live and export workers. |
| What comes with the editor? | The helper opens and resizes its own window and can report its HWND. The [Windows implementation](https://github.com/emulette/plughost/blob/v0.7.0/crates/plughost-helper/src/editor/windows.rs) handles monitor DPI changes. | Velto owns the native window, event pump, focus, DPI and teardown. |

plughost saves substantial work and also supports CLAP. Packing the two fragments into one quantum would hide the second transport position. Padding every short call would advance plugin state through extra frames. Reconsider plughost if an adapter can preserve discontinuities, bound added delay under bursts and recover without blocking. A synchronous worker wrapped in another queue would also need its own scheduling and failure policy.

## Keep the native interface inside the worker

Use a separate trusted scanner for discovery. Resolve the selected module and processor class ID before launch. Default to one worker per ordered chain. To isolate B in A → B → C, partition into three workers and budget all three delays. Keep unaffected chains running after a fault. Never load plugin code in the engine, UI or script worker.

For example, at 48 kHz a configured lead of two 128-frame blocks adds 256 frames (5.33 ms) for one worker or 768 frames (16 ms) for three in series, before native plugin latency. This is scheduling arithmetic. Actual scheduling margin and deadline misses need measurement.

The Rust worker calls a versioned C function table. Pass structure sizes, fixed-width counts, opaque local handles and caller-owned spans with explicit capacities and lifetimes. Keep SDK pointers, allocation, reference counting and exception handling in C++. Return status codes and bounded diagnostics. Validate layouts on both sides. Never send handles, pointers or C++ objects as wire data.

| Worker call group | Input and result |
| --- | --- |
| Create, configure, release | Resolve an authorized class, negotiate buses, sample format, rate in Hz, maximum frames and mode. Return a local handle and limits, or fail before activation. Release on the owning thread after processing stops. |
| State, parameters, view | On the main thread, exchange bounded state bytes, parameter metadata and gestures. Attach or remove a view locally. Return explicit unsupported or invalid-state errors. |
| Process | On the worker processing thread, borrow the prepared buffers, event and parameter spans, frame count and context for one call. Report bounded output counts and status. Retain no borrowed pointers. |

## Separate control from the realtime path

1. The engine checks the request origin and module identity on scan, launch and restart. Offline export has a separate local confirmation. Check the caller's action permissions and MCP exposure separately. [Script permissions](automation.md) and process isolation do not sandbox native code. A project, preset, template, layout or script cannot authorize a module. Preview must cause no native side effects.
2. Use a private control channel for version and capacity negotiation, lifecycle, state, editor requests and diagnostics. Scope each request to a session endpoint, generation and sequence. Use a fresh scope when replacing the project or export attempt. On seek or plan replacement invalidate outstanding work before publishing the replacement. Reject stale replies and old worker exits. Never reuse a live mapping for a new worker.
3. Allocate bounded single-producer, single-consumer rings in both directions before activation. Publish a completed slot with release ordering and consume with acquire ordering using verified process-shared atomics. Validate generation, continuous stream frame range, counts and offsets against local limits before use. Reserve descriptor capacity for short fragments. A loop wrap changes project time while the stream counter continues.
4. The callback attempts one submission per fragment and reads only the due output range. Bound work per callback. Never wait, spin, allocate, perform control I/O or reclaim mappings there. If the input ring is full, mark that range missing. For missing or late output, use latency-aligned dry input for effects or silence for instruments. Drop expired results, flag discontinuity and count misses. Reserve note releases. Let the control thread resynchronize and retire old mappings after users detach.
5. On exit, malformed control data, deadline expiry or revoked trust, invalidate first. Close editor bindings, stop the affected worker and report the fault. Recheck the request and restore a known checkpoint in a fresh generation before making it active. Avoid replaying unacknowledged edits. Limit retries and leave a bypassed placeholder with explicit retry when recovery fails. Faults and restarts do not edit the project or add undo steps.

## Connect identity, parameters and the editor

Use the project identity model for built-in and third-party devices. A type is identified by format and processor class ID. A placed instance keeps its ID on moves and gets a new one on copy. Chain indices, paths and worker generations are transient. Store opaque component and controller snapshots as immutable project-relative resources outside the [4 MiB text limit](../engine/src/format.rs). Keep references alive across undo, templates, copies, missing plugins and queued exports. Restore component state, pass it to [the controller](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IEditController.html) via `setComponentState`, then restore its own saved state when present.

Map instance ID and native [ParamID](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ParameterInfo.html) into the common parameter interface. Preserve normalized values in [0, 1], native display text, units, steps, read-only and automation flags. Route native gestures and built-in controls through the same revision-checked [session edits](../engine/src/session.rs), grouping a committed gesture into one undo step. Suppress feedback echoes. Expose permitted operations through the [command catalog](../engine/src/api.rs) for panels, GUI, CLI, MCP and scripts. Ship generic controls and recovery actions in the application.

On the worker UI thread, create a floating per-monitor DPI-aware window. Check `kPlatformTypeHWND`, set the frame and attach [IPlugView](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugView.html) to a local HWND. Pump messages and forward focus changes. Respect resize constraints and answer a changed `resizeView` with `onSize` in the same call stack. Windows view rectangles use physical pixels. At attachment and on [WM_DPICHANGED](https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged), offer [content scaling](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugViewContentScaleSupport.html) at DPI / 96. Apply the suggested outer bounds without scaling the plugin's rectangle twice. On close, call `removed`, detach the frame and release the view. Keep generic controls available if the view fails.

## Align time, routing and exports

The [time map](../protocol/src/time_map.rs) accumulates quarter notes across meters. One bar of 6/8 adds three quarters. [Scheduling](../engine/src/audio/graph/hosted.rs) splits at rounded tempo and meter changes, loop wraps and input boundaries. Each processor gets a [ProcessContext](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ProcessContext.html) at its first input frame, accounting for routed delay and earlier processors. Tempo ramps use the instantaneous BPM at that frame. Note positions use the integrated map at the event frame. Cycle bounds and bar starts use quarters.

For a running instance, query `parameters` by `instance_id`. A native row such as `plugin:fx:vst3_42` identifies the standard ParamID, separate from offline adapter keys. `get_parameter` reads the normalized startup value or the curve at a supplied beat. Edit the lane with `edit_curves` in the normal revision and undo order. Scripts need `plugins.read` with `project.read` for the metadata and `plugins.write` with `project.write` for edits. No curve grants execution. Missing or non-automatable IDs reject the plan.

[Lane preparation](../engine/src/plugins/host/schedule.rs) resolves shared axes and transforms before the callback. Boundaries, holds and returns to the startup value use absolute frame rounding. Curved spans are approximated with linear segments. A plan allows 500,000 prepared points and each worker allows 32 automated parameters. Packets hold 256 changes. Dense packets split into shorter fragments. Scheduled values take precedence over editor gestures at the same offset. Native input queues are preallocated. Controller enumeration accepts up to 4,096 parameters per device within the 1 MiB handshake limit.

Each live worker adds 1,024 frames once to the summed native latency. The normal routing limits still apply. `tail_frames` on an instance reports the native tail, with 4294967295 meaning infinite. Live tails add in series and take the longest parallel path, capped at 30 seconds. A reported layout or latency change invalidates the worker. Recovery requires a new launch.

The [export queue](../engine/src/exports.rs) checks each mix and stem against the original mute, solo and routing masks. Required enabled devices must be pinned and discovered. A stem fed only by an auxiliary return includes the path to that insert and its keys, excluding later processors and their separate keys. A direct local GUI or CLI call with `request_plugin_hosts: true` requests a prompt per chain per output attempt. The batch can pin up to 32 chains and 256 MiB of state resources. Every retry needs new permission. Live grants, mappings and editor gestures stay out of exports. A refusal, missing resource, unprepared media source or unsupported processor fails explicitly.

The [offline worker](../engine/src/plugins/host/offline.rs) uses `kOffline` for VST3 or `CLAP_RENDER_OFFLINE` for CLAP, rechecks the fingerprint and restores the frozen state. Each fragment waits up to two seconds for its matching reply, with cancellation. This path adds no live pipeline delay. The writer primes and trims native and routing latency before counting output frames. Batch `tail_frames` adds a fixed zero to 30 seconds of drain to all outputs, including stems with no reported tail. Zero preserves the requested duration. Faults and stale replies prevent publication. No existing file is overwritten.

## Build and distribution

Pin [SDK 3.8.1 build 84](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/README.md) and its recursive submodule revisions. Supply a verified SDK root to an optional worker build. With [CMake 3.25 or newer](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/CMakeLists.txt), link `sdk_hosting` into the bridge, disable examples and VSTGUI, and match MSVC x64, runtime and configuration to the Rust target. Keep normal builds SDK-free. Package matching worker and protocol versions. Other platforms need their own module loaders, window integration and checks. Defer x86 bridging and VST2.

The [SDK license](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/LICENSE.txt) is MIT. Retain copyright and license notices for distributed copies or substantial portions. Check trademark rules separately and keep [VST2 licensing](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Licensing.html) separate. [plughost and its helper](https://github.com/emulette/plughost/blob/v0.7.0/README.md) require matching versions, Rust 1.92 or newer and a choice of MIT or Apache-2.0. Include applicable SDK header and dependency notices when distributing the helper. Neither route supplies rights to distribute third-party plugins.

## Reproduce the control check

Run from the repository root with Python 3.10 or newer. The [probe](../tools/vst_contract.py) and [tests](../tools/vst_contract_tests.py) use the standard library.

```powershell
python -B tools/vst_contract.py
python -B -m unittest discover -s tools -p vst_contract_tests.py -v
```

The probe uses two successive Python processes with private pipes. A 28-byte echo token contains `VCT1` and three little-endian unsigned 64-bit fields for scope, generation and sequence. Sequence zero acknowledges startup. The first worker withholds its next reply. At the 50 ms deadline the gate invalidates that generation. After one restart, replaying the old token must fail even though sequence numbers repeat. Only the current echo completes the request. A failed check exits unsuccessfully.

The tests inject time and approval decisions. They check the exact deadline, broken pipes, stale exits, duplicates, malformed frames, revocation and the one-restart limit. These are probe settings. The check establishes no plugin compatibility or realtime guarantees. Real state round trips, shared-memory ordering and timing during processing, editor behavior across monitors, actual latency, audio and exports remain unverified.
