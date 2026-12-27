# Choosing a VST3 host for Velto

English | [中文](plugin-host.zh.md)

For Windows x64, **use [Steinberg VST3 SDK 3.8.1](https://steinbergmedia.github.io/vst3_dev_portal/pages/Versions/Version%2B3.8.1.html) behind a small C ABI inside a Rust worker**. Keep scheduling, permissions, recovery and project state in Velto. This is a design proposal. The [control probe](../tools/vst_contract.py) exercises message lifetimes only. Neither backend has been built or tested with plugins here.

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

1. The engine checks local approval for scanning and loading the resolved module, including on restart and export. Check the caller's action permissions and MCP exposure separately. [Script permissions](automation.md) and process isolation do not sandbox native code. A project, preset, template, layout or script cannot authorize a module. Preview must cause no native side effects.
2. Use a private control channel for version and capacity negotiation, lifecycle, state, editor requests and diagnostics. Scope each request to a session endpoint, generation and sequence. Use a fresh scope when replacing the project or export attempt. On seek or plan replacement invalidate outstanding work before publishing the replacement. Reject stale replies and old worker exits. Never reuse a live mapping for a new worker.
3. Allocate bounded single-producer, single-consumer rings in both directions before activation. Publish a completed slot with release ordering and consume with acquire ordering using verified process-shared atomics. Validate generation, continuous stream frame range, counts and offsets against local limits before use. Reserve descriptor capacity for short fragments. A loop wrap changes project time while the stream counter continues.
4. The callback attempts one submission per fragment and reads only the due output range. Bound work per callback. Never wait, spin, allocate, perform control I/O or reclaim mappings there. If the input ring is full, mark that range missing. For missing or late output, use latency-aligned dry input for effects or silence for instruments. Drop expired results, flag discontinuity and count misses. Reserve note releases. Let the control thread resynchronize and retire old mappings after users detach.
5. On exit, malformed control data, deadline expiry or revoked trust, invalidate first. Close editor bindings, stop the affected worker and report the fault. Recheck approval and restore a known checkpoint in a fresh generation before making it active. Avoid replaying unacknowledged edits. Limit retries and leave a bypassed placeholder with explicit retry when recovery fails. Faults and restarts do not edit the project or add undo steps.

## Connect identity, parameters and the editor

Use the project identity model for built-in and third-party devices. A type is identified by format and processor class ID. A placed instance keeps its ID on moves and gets a new one on copy. Chain indices, paths and worker generations are transient. Store opaque component and controller snapshots as immutable project-relative resources outside the [4 MiB text limit](../engine/src/format.rs). Keep references alive across undo, templates, copies, missing plugins and queued exports. Restore component state, pass it to [the controller](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IEditController.html) via `setComponentState`, then restore its own saved state when present.

Map instance ID and native [ParamID](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ParameterInfo.html) into the common parameter interface. Preserve normalized values in [0, 1], native display text, units, steps, read-only and automation flags. Route native gestures and built-in controls through the same revision-checked [session edits](../engine/src/session.rs), grouping a committed gesture into one undo step. Suppress feedback echoes. Expose permitted operations through the [command catalog](../engine/src/api.rs) for panels, GUI, CLI, MCP and scripts. Ship generic controls and recovery actions in the application.

On the worker UI thread, create a floating per-monitor DPI-aware window. Check `kPlatformTypeHWND`, set the frame and attach [IPlugView](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugView.html) to a local HWND. Pump messages and forward focus changes. Respect resize constraints and answer a changed `resizeView` with `onSize` in the same call stack. Windows view rectangles use physical pixels. At attachment and on [WM_DPICHANGED](https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged), offer [content scaling](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugViewContentScaleSupport.html) at DPI / 96. Apply the suggested outer bounds without scaling the plugin's rectangle twice. On close, call `removed`, detach the frame and release the view. Keep generic controls available if the view fails.

## Align time, routing and exports

Use [Project::seconds_per_beat and Project::routing](../protocol/src/lib.rs). For denominator `d`, convert project beats to quarter notes with `beat × 4 / d`. One bar of 6/8 spans six project beats and three quarter notes. Keep the quarter-note tempo unchanged. Fill [ProcessContext](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ProcessContext.html) at each fragment's first input frame with sample rate, project sample position, transport flags, tempo, meter, musical position, bar start and cycle bounds. Mark only known fields valid. Rebase events and automation to offsets in `[0, numSamples)`.

Choose a fixed pipeline delay in frames per worker covering the largest admitted callback burst plus scheduling margin. A 256-frame burst can submit two 128-frame chunks before the helper runs. One chunk of lead time cannot cover this case. In graph order, align incoming paths to the largest arrival time at each sum, then add the node's [reported latency](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IAudioProcessor.html) and each worker delay once. Include bypass and sidechain paths. On `restartComponent(kLatencyChanged)`, requery on the control side, prepare new compensation and swap plans at a boundary. A changed bus layout also needs validation before activation.

Extend the [export queue](../engine/src/exports.rs) snapshot with pinned state resources. Give each job ID and attempt separate offline workers. Preserve the [WAV worker's](../engine/src/audio/wav.rs) original audibility mask, stem routing and absolute frame range. Offline work can wait with cancellation and a deadline. Compute its actual delay independently of the live pipeline, pre-roll and trim to align stems. Keep the requested length by default. For explicit tail inclusion, bound finite and infinite tails under one batch policy. Fail on a lost worker or unhandled latency change before publication. Preserve cancellation and no-overwrite checks.

## Build and distribution

Pin [SDK 3.8.1 build 84](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/README.md) and its recursive submodule revisions. Supply a verified SDK root to an optional worker build. With [CMake 3.25 or newer](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/CMakeLists.txt), link `sdk_hosting` into the bridge, disable examples and VSTGUI, and match MSVC x64, runtime and configuration to the Rust target. Keep normal builds SDK-free. Package matching worker and protocol versions. Other platforms need their own module loaders, window integration and checks. Defer x86 bridging and VST2.

The [SDK license](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/LICENSE.txt) is MIT. Retain copyright and license notices for distributed copies or substantial portions. Check trademark rules separately and keep [VST2 licensing](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Licensing.html) separate. [plughost and its helper](https://github.com/emulette/plughost/blob/v0.7.0/README.md) require matching versions, Rust 1.92 or newer and a choice of MIT or Apache-2.0. Include applicable SDK header and dependency notices when distributing the helper. Neither route supplies rights to distribute third-party plugins.

## Reproduce the control check

Run from the repository root with Python 3.10 or newer. The [probe](../tools/vst_contract.py) and [tests](../tools/vst_contract_tests.py) use the standard library.

```powershell
python -B tools/vst_contract.py
python -B -m unittest discover -s tools -p vst_contract_tests.py -v
```

The probe uses two successive Python processes with private pipes. A 28-byte echo token contains `VCT1` and three little-endian unsigned 64-bit fields for scope, generation and sequence. Sequence zero acknowledges startup. The first worker withholds its next reply. At the 50 ms deadline the gate invalidates that generation. After one approved restart, replaying the old token must fail even though sequence numbers repeat. Only the current echo completes the request. A failed check exits unsuccessfully.

The tests inject time and approval decisions. They check the exact deadline, broken pipes, stale exits, duplicates, malformed frames, revocation and the one-restart limit. These are probe settings. The check establishes no plugin compatibility or realtime guarantees. Native builds, state round trips, shared-memory ordering and timing, editor behavior across monitors, actual latency, audio and exports remain unverified.
