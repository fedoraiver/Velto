# Hosting VST2, VST3 and CLAP in Velto

English | [中文](plugin-host.zh.md)

Velto uses [Steinberg VST3 SDK 3.8.1](https://steinbergmedia.github.io/vst3_dev_portal/pages/Versions/Version%2B3.8.1.html) behind a small C ABI inside a Windows x64 Rust worker. The optional VST3 bridge uses C ABI 9 and requires [four named exports](../engine/src/plugins/host/bridge.rs). [Private worker IPC version 22](../engine/src/plugins/host/ipc.rs) carries [per-note expression](note-expression.md), VST2 channel declarations, editor placement updates, client measurements and instrument wake requests, checks the shared memory size before opening the mapping and supports [mapped parameter reads and staged edits](adapters.md). The built-in [CLAP host](../engine/src/plugins/host/clap/mod.rs) uses the [CLAP 1.x C ABI](https://github.com/free-audio/clap/blob/main/include/clap/plugin.h) directly. Only groups that include VST3 need the bridge. The Windows x64 worker hosts VST2 directly in Rust. Real plugins, audio and exports remain unverified.

## Start and stop a native chain

Use [discovery](plugin-discovery.md) and [place a device](plugin-history.md) with an exact fingerprint. Keep the device enabled. Start the engine with the desired sample rate or select it in audio settings. Before a device opens the worker uses the selected rate, defaulting to 48000 Hz. A different actual rate requires stopping and restarting the host.

By default, adding or replacing a catalog plug-in with a module fingerprint from a track header, Mixer, Browser or Inspector starts that instance in isolation. Manual offline placeholders and placing saved state do not trigger startup. For a supported view, Velto waits for the editor to open or receive focus before showing the [plug-in wrapper](plugin-wrapper.md). A running instance without a supported editor opens on **Parameters**. Both options are on by default in **Settings → Plug-ins**. Turn off automatic opening to keep the host running without showing a window. Turn off automatic startup to make both steps manual. These preferences are independent of project history. Undoing the edit removes the placement and cancels a pending open. Opening a project, restoring a layout or receiving a device edit from another client never starts a new instance by itself.

Velto waits up to 120 seconds for the worker to load a plug-in and gives the native editor its own 120-second opening window. Opening runs asynchronously. Requesting the window again while it is pending does not create another instance. Use the host and editor status to distinguish a pending request from a failure.

With the factory `plugin.open_editor` mouse binding, double-click a placed device to start it if necessary and request its wrapper. If opening fails, check the instance in Inspector. Closing a window leaves the device running. When you explicitly open a stopped device after an engine restart, Velto can rebuild an empty catalog from local metadata and cached scans. It checks the saved format, class and fingerprint before starting. If class information is missing, check the plug-in folders and scan the module in Settings. A scan leaves the fingerprint saved in the project unchanged. If the binary changed, restore the matching version or explicitly replace the device. The desktop reports failed groups even when the Inspector is closed. Check the group before restarting it.

In **Inspector → Plug-in devices**, find the device on its track. Choose **Start chain…** to include adjacent enabled devices without a host, or **Start isolated…** for this instance alone. The Inspector shows startup progress, errors and failed groups. **Stop group** targets the displayed generation and stops every instance in that group. For a failed group it clears the fallback. Opening the Inspector or restoring a layout never requests a launch.

From the CLI, send each request separately. Replace the sample revision, instance and generation with current values. Start, stop and restart are session operations outside project history. The last two examples are alternatives for a failed generation.

```json
{"op":"list_plugin_hosts"}
{"op":"control_plugin_host","revision":42,"action":"start","instance":"fx","isolated":false}
{"op":"control_plugin_host","revision":42,"action":"stop","instance":"fx","generation":7}
{"op":"control_plugin_host","revision":42,"action":"restart","instance":"fx","generation":7}
```

- The desktop launched by the engine trusts local plug-ins by default. Its verified connection can discover, scan, start, restart and open editors without a Velto confirmation dialog, including after a restart. A separately connected GUI or CLI needs local approval or a matching remembered decision for native launches. A client label cannot establish desktop identity. Native code runs with your account privileges. Worker isolation limits crash propagation and provides no sandbox. System permissions and vendor licensing still apply. Discovery, source text, history, scripts and layouts cannot authorize execution. MCP can read status. Host control is excluded from scripts, transactions and previews.
- Poll `list_plugin_hosts` until `busy` is false. Check `formats.vst2`, `formats.vst3` and `formats.clap` separately. Refresh after repairing the bridge. `format_diagnostics.vst3` reports a missing file, incompatible architecture or missing ABI exports before loading code. `error_kind` distinguishes a refused request from a startup or host failure. See `error` for details. `available` means at least one format is available. `hosts` reports each track, generation, sample rate, latency in frames, misses and instances. Each instance has `instance`, `format`, `plugin_id`, `class_id`, `editor_supported`, `module_id`, `fingerprint`, native `latency_frames`, `instrument`, `editor_open`, `editor_focused`, `text_input` and `editor_metrics`. Only open views on the current generation. Closing the editor leaves its host running. The public response contains no keyboard events or native handles. Look under `inactive` for enabled instances with no processing worker. In Inspector or the wrapper, search **Parameters**. Native startup values are read-only. Check the effective parameter capabilities before editing a mapped field or creating automation.
- The default group covers the selected device and adjacent enabled, unhosted devices. Start a middle slot with `isolated: true` first to split a chain. An instrument must occupy the first slot. Only a VST2 instrument with audio inputs can share its track with media clips or incoming audio. An insert with a sidechain or an auxiliary output runs alone. Start adjacent devices separately. Stop any member to revoke the entire group. An optional generation prevents a stale stop. Bypass, incompatible moves, external reload and project switches invalidate affected bindings. Inserting an instrument before a ready effect group can shift the group intact. Velto keeps the running group only if its track, slots, order, module identities, state and routing still match.
- Each worker adds 1024 frames to native latency in the live graph. The plan replaces the occupied insert reservations and passes through the existing routing limits. Missing output uses aligned dry signal or instrument silence. Input overflow, persistent misses, worker failure or a reported configuration change retire the worker. Check `failed` for the retained delay and `fallback` (`dry` or `silence`). Retry the same group or stop it to clear the fallback. Offline exports require separate approval. Hosting a processor grants no Warp or pitch-preservation capability.
- For VST3, install the matching `velto_vst3.dll` beside the engine. The worker rejects older bridges and incompatible block sizes. The worker restores version 1 component and optional controller streams and checks their bytes. Each instance reports `state_version` (null until saved) and `state_history`. With `notified_gestures`, an approved editor can commit [verified edits](plugin-history.md). With `unavailable`, editor changes are transient. For edits the plug-in does not report, check `can_save_state` and [save a snapshot](plugin-history.md) before closing the host.

Before the managed desktop closes, it checks plug-in state. If an instance and blocking stage appear, stay open to save the sound in Inspector, then save the project. You can check again or close Studio and let the engine recheck and retain any unsafe state. `stage=readback` identifies a change, unstable reads or a verification failure. `stage=exit` means Stop was sent and process exit is still pending. Once the last participant leaves, verified groups can exit independently. Reopen the existing session in **Settings → Sessions** to review unsaved sounds, unverified states or recovery snapshots held only in memory.

### Local approval and file identity

On Windows x64, the engine-launched desktop retains its verified direct access. For an eligible, separately connected local GUI or CLI, choose **Deny**, **Allow once** or **Trust this plug-in and don't ask again** in the native dialog. The last choice covers live loading and editor access, including eligible ARA requests. A mixed chain asks for each untrusted identity. Declining one item discards the pending choices. A cancelled ARA start cannot add a record. Offline exports, shortcut forwarding and automatic state saving keep their own approval rules.

In **Settings → Plug-ins → Trusted local plug-ins**, choose **View trusted plug-ins**. Verify the path, format, class and SHA-256 before choosing **Revoke trust**. Revocation affects future approvals and pending checks. Running instances remain open. Only the verified desktop can call `list_plugin_trust` or pass a current opaque entry `id` to `revoke_plugin_trust`. Both return `entries`. Managed sessions also require global `plugins` and `files` access. Neither operation changes the project revision or undo history. No command grants lasting trust.

[Trust records](../engine/src/plugins/trust.rs) are scoped to the Windows user and settings path. An altered module, path, class, format or fingerprint requires another decision. If Velto cannot verify the file or the trust store, only a one-time decision is possible. Stored decisions confer no permissions on scripts, actions, nested requests or remote participants.

### Worker startup

One pending request may reserve an [empty worker](../engine/src/plugins/host/ipc/prewarm.rs) for up to three seconds. The child receives no plug-in, checkpoint or audio mapping before approval. Checkout waits up to four milliseconds. The engine rechecks the project, source, grant and ordered device chain before and after checkout and after any cold creation. A failed or expired reservation can fall back to a fresh process before `Start`. A stale request fails, and a dispatched start is never retried. Restart reads the saved checkpoint after approval.

Each slot [locks and checks its main file](../engine/src/plugins/host/worker/binaries.rs). Only matching paths, formats and stable volume and file IDs under live locks may share a digest during one startup. Each slot still checks its own approved fingerprint. VST3 and ARA check module identity after creation returns. This provides no pre-initialization guarantee for the SDK loader and does not verify adjacent libraries or bundle dependencies.

## Place an open editor on the desktop

Only the [verified desktop connection](../engine/src/session/plugin_editor.rs) can send `place_plugin_editor`. The engine checks the live desktop process, project revision, instance, host generation, current chain and approved open editor. A visible placement requires valid project text.

The [surface](../protocol/src/editor_surface.rs) describes a viewport in physical pixels. Measure `x` and `y` from the main client area's top left. Both must be nonnegative. The right and bottom edges must be at most 65,535. A visible viewport requires positive `width` and `height`. The optional `scroll_x` and `scroll_y` locate its top left within the full editor client. Each defaults to zero and accepts 0–16,384 pixels. The rectangle and offsets already include DPI scaling. Send wrapper zoom separately as `scale` (0.25–8). Use `visible: false` to hide a view without closing it or `surface: null` to restore its separate frame.

A reply with `pending: true` acknowledges the queue. In `list_plugin_devices`, check `editors[instance]` for the current `generation`. The fields `pending` and `error` cover editor operations. For placement, wait for a later report with `editor_open: true`, `placement_pending: false` and `placement_error: null`. The desktop discards stale replies and rechecks the current visible target before requesting focus. The [engine](../engine/src/plugins/host/placement.rs) keeps one replaceable pending placement per instance, drops stale moves and requests restoration if the verified connection disappears. Placement neither grants editor access nor changes project history.

The [worker UI thread](../engine/src/plugins/host/worker/placement.rs) verifies the studio process, window class and caption. The worker retains its VST2, VST3 or CLAP frame and child windows. It cloaks the frame with DWM and uses [Windows Graphics Capture](../engine/src/plugins/host/worker/capture.rs) on that frame alone. No screen coordinates, process ID or window handle can select a capture source through the public API. If embedding fails, the worker attempts to restore the separate window without restarting the processor. Loss of the worker control channel follows the group failure path.

The desktop creates a [private mailbox](../local/src/editor.rs) per editor lifetime and full client size. A visible `surface.stream` carries a random 16-byte `nonce`, `width` and `height`. Each dimension is 1–16,384 pixels, with at most 16,777,216 pixels per image and 256 MiB of desktop frame slots in total. On the CPU path, a capture thread reads back D3D11 BGRA rows into a single replaceable frame. The [desktop](../ui/src/wrapper/texture.rs) uploads changes to an egui texture. Moving, clipping and layering the image stay local to the desktop.

On a matching adapter, Windows Graphics Capture can publish a shared D3D11 texture to a [DX12 desktop](../ui/src/wrapper/texture/gpu.rs). The desktop copies it into its own image. Up to 32 GPU allocations share a 256 MiB budget. A slot busy for 250 ms falls back to CPU transport. Only unread frames can be reclaimed. If retirement leaves no CPU frame, the desktop binds a fresh CPU stream before accepting input. An incompatible adapter or unavailable renderer uses CPU transfer.

After layout, the desktop checks the hit layer, clipping, scroll and focus. The [input relay](../engine/src/plugins/host/worker/relay.rs) checks the foreground studio and addresses only the verified frame or its own same-thread children. It uses local window messages for buttons, movement, wheel, keys and text. Losing focus or overflowing the 128-event queue cancels pending input. The product never injects these events into the system input queue.

For an approved open view, `editor_metrics` can report the full client `width` and `height` before clipping (1–16,384 physical pixels each), `dpi`, requested `scale` and `scale_status`. The status is `unrequested`, `applied`, `unsupported` or `error`. If scaling is unsupported or fails, the editor can remain embedded. The worker requests content scaling from VST3 and CLAP when the zoom or desktop DPI changes. VST2 supplies its own size. The [wrapper](plugin-wrapper.md) uses the measured size for layout and scrolling.

## Check an instrument's signal

In **Inspector → Plug-in devices**, expand **Instrument signal** on a running instrument. In `list_plugin_hosts`, look for `signal` on the matching instrument in `hosts[].instances[]`. This read-only snapshot combines the current arrangement and the latest transport report. If routing cannot be resolved, check the top-level `routing_error`.

1. **Check the note source.** Under `signal.sources[]`, find the instrument track or the relevant part. Check `playing` and `beat` on `signal`. Each source's `notes_at_beat` counts written notes spanning the playhead, including their start and excluding their end. A zero can mean a gap. Check `next_note_beat` and, while looping, `notes_in_loop` for notes overlapping the loop. These counts ignore sustain, voice limits and processing delay.
2. **Check live input separately.** If input follows the selected track and `selected_target` is false, select an enabled source for this instrument. Selection does not affect arrangement playback. Check the part’s MIDI channel and output number (`output_pair`). A part’s `live_channel_override` applies to live input.
3. **Trace the output.** Check mute, solo, gain, the main route and enabled sends through downstream tracks to the master. Compare track and master peaks, then check the device output channels and `audio_error`. The `audible` flag describes routing. Even a master peak can come from another source.

Compare the following totals on the same `hosts[]` group across two reports with the same `generation`. A replacement worker starts new counters.

| Group field | What an increase means |
| --- | --- |
| `queued_arrangement_note_ons`, `queued_live_note_ons` | The worker's input queue accepted note-ons from the arrangement or live input, respectively. This does not confirm that the plug-in processed them or produced audible output. |
| `misses` | An input submission failed or a due output range was incomplete. One miss can affect many frames. |
| `late_output_frames` | These output frames were unavailable at their deadline. The graph substitutes silence for missing instrument output. The group's `latency_frames` is the sum of native delays plus `pipeline_frames` (1,024 frames). Late frames do not add to that delay. |

For a short live tap released normally before its first processing fragment, Velto keeps the note-on for that fragment and schedules the release in the next one, even with transport stopped. Explicit cancellation can discard a pending attack. After the last key release, an idle foreground stream waits for the callback to consume pending events and drain the tail before closing. An explicit device handoff still releases the stream.

While transport is stopped in a foreground or realtime session, a left mouse press in a running instrument’s approved native editor can request output. Embedded and separate modes use the same worker window. The [mouse observer](../engine/src/plugins/host/worker/mouse.rs) checks for presses on the visible frame or its children on that worker's UI thread. Any control can trigger brief processing, even a silent one. Opening, focusing or hovering alone cannot. The worker sends a coalesced activity signal for its generation without mouse coordinates or window handles.

The plug-in decides whether to audition a note. Velto keeps the playhead still and sends no MIDI for the click, so `queued_live_note_ons` can stay unchanged. The preview follows the existing output routes. Allow for device startup and path latency. The processing budget covers at least two seconds or the reported tail up to 30 seconds if longer. A [captured hold](../engine/src/plugins/host/worker/pointer.rs) can renew processing at most once every 250 ms for up to 30 seconds. Renewals extend the remaining budget without adding durations together. Only a new press can reopen output after it closes. If the keys remain silent, check the plug-in's preview settings and output bus. A vendor window on another thread can miss this wake path.

## Use a VST2 device

[Discover and scan](plugin-discovery.md) only Windows x64 DLLs you trust. A scan runs the module and creates a VST2 instance. Velto has no x86 bridge.

### Read a layout diagnosis

1. In **Settings → Plug-ins**, check **Last scan** and **Declared channels (in / out)**. `list_plugins` reports the raw channel counts in the module’s `scan.declared_io.inputs` and `scan.declared_io.outputs`. Zero is a reported count. **Unknown** means the record has no declaration. A processor can be identified even when `scan.outcome` is `unsupported_layout`.
2. Choose **Revalidate** for a cached refusal under earlier channel limits or a ban on instruments with audio inputs. If the ID or fingerprint is missing, run **Discover plug-ins** first. Revalidation sends `scan_plugin` with the current `id` and `fingerprint`. Refreshing the catalog leaves the refusal in place. New placements and startup stay blocked until a fresh scan clears the error. A new failure shows **Rescan**. A longer timeout cannot correct invalid counts.
3. Check **Host preflight** separately. It checks the catalog entry and availability of that format’s host. A **Choose in Browser** suggestion leaves the existing device and state unchanged. Select the suggested linked format explicitly to use it. A successful scan or preflight cannot confirm instance startup or audible output.

### Check the channels and role

The [worker](../engine/src/plugins/host/vst2/mod.rs) checks the approved path and fingerprint, opens `VSTPluginMain` or the legacy `main` entry point and checks the instance’s `uniqueID` against the selected class. A mismatch fails the group. Use a single non-shell processor that declares 32-bit floating-point replacing support and supplies the corresponding callback.

- **Channels.** VST2 declares a nonnegative input count and at least one output. Velto pairs adjacent pins in each direction. A lone input, including the last pin of an odd count, receives `(L + R) / 2`. Unconnected inputs receive silence. Velto copies a lone output to both sides.
- **Example.** A processor declaring 3 input channels and 5 output channels has 2 input buses and 3 output buses. The third input channel receives the average of sidechain 1’s left and right signals. The fifth output channel feeds both sides of auxiliary output 2. In `list_plugin_hosts`, compare the live `declared_io` on `hosts[].instances[]` with the bus counts `audio_inputs` and `audio_outputs`. For each direction, divide the channel count by two and round up.
- **Role.** A synth flag or category identifies an instrument even with audio inputs. The worker also treats zero-input processors as instruments. An instrument must occupy the first insert and accept MIDI. An explicit refusal fails startup. An unknown answer requires a synth flag, synth category or a MIDI request from the plug-in. Place the instrument on a source track without media clips or incoming audio. If the running VST2 instrument reports an input bus, you can then add media or route audio to it. Keep a zero-input instrument on a source track. Velto aligns arrangement and live notes with the audio arriving at the first insert and skips the track’s built-in synth. See the [FL Studio VSTi Multi setup](fl-studio.md) for a three-part example.

### Control the running instance

- **Parameters.** Velto accepts 0–4,096 VST2 parameters and requires a reader when any are declared. `plugin:fx:vst2_0` targets the first parameter of instance `fx`. The suffix is a zero-based decimal index. Startup values are read-only. Check `automatable` in the instance’s `parameters` before using `edit_curves` with normalized values from 0 to 1. Automation requires both `declared_automatable` and a setter. VST3 adapter mappings cannot target VST2.
- **Timing.** The worker splits processing at parameter changes and applies each value at its offset. The VST2 clock follows the absolute project frame, tempo ramp and input latency for that stage. Stopped transport holds the original position. The plug-in cannot control Velto’s transport or send MIDI events back to Velto.
- **Editor and state.** If `editor_supported` is true, open the running instance’s Win32 editor. The plug-in handles its own keys. Check `can_save_state` and explicitly [save the state](plugin-history.md) before stopping. VST2 editor gestures, focus loss and closing the window do not save changes automatically. When the worker saves program parameters instead of a bank, it preserves the value underneath a temporary curve write only on an exact readback. A different value or an intervening editor notification invalidates that evidence. State verification may then reject an undo.

## Use a CLAP device

Use the same [plug-in manager](plugin-discovery.md), Inspector and host controls for all three formats. The engine pins the CLAP format, exact descriptor ID, path and binary fingerprint at launch. The worker checks the binary again and verifies the created instance’s ID. A mismatch fails the group.

- **Audio ports.** Route by [port index](../engine/src/plugins/host/clap/ports.rs) in enumeration order. IDs must be valid and unique within each direction. Each direction with ports must mark exactly port 0 as main. A main output is required. Even unused ports must be mono or stereo with a matching type if specified. The worker uses 32-bit samples, averages L and R for mono input and duplicates mono output. Unwired inputs receive silence. Unwired outputs are discarded.
- **Notes.** Effects have audio inputs and cannot have note inputs. Instruments have no audio input. All parts share the first compatible note input. Velto accepts CLAP notes on port indices 0–32767 and MIDI 1.0 on 0–65535. When both are available on that port, Velto uses CLAP unless the port prefers MIDI. More than 65536 note inputs, invalid or duplicate note port IDs, note outputs and instruments without a compatible input are rejected. Per-note modulation is unsupported. A configuration change request retires the group. Start the new group explicitly.
- **Editor.** When `editor_supported` is true, choose **Open native editor…** in the Inspector for that running instance. The worker embeds the [CLAP Win32 view](https://github.com/free-audio/clap/blob/main/include/clap/ext/gui.h) in its own frame. Focus and close apply only to the same host generation. A normal close leaves the instance running. A worker may retain up to two eligible hidden CLAP views for 30 seconds. Reopening requires fresh approval for the same instance. Cancellation, failed handoff, state reload or teardown destroys the view. The plug-in keeps its own keys. Use the generic parameter view if the plug-in only offers a floating window. Save state explicitly before stopping the host.
- **Parameters.** Choose **Plug-in parameter** in the curve editor. For example, `plugin:fx:clap_42` uses decimal ID 42. The [parameter extension](https://github.com/free-audio/clap/blob/main/include/clap/ext/params.h) supplies startup values and ranges. The Inspector and API use normalized values from 0 to 1. The worker converts scheduled values to plain units and truncates stepped values. Hidden and read-only parameters cannot receive automation. The engine rejects a mismatched format, unknown ID or unavailable automation.
- **State.** With `state_history: "explicit_capture"`, choose **Save plug-in state** on the running instance or send the request below from the local CLI. Use the displayed revision and generation. The worker reads the [single state stream](https://github.com/free-audio/clap/blob/main/include/clap/ext/state.h) twice under the processing gate. Matching bytes of at most 64 MiB enter [shared history](plugin-history.md) as one change. Repeating an unchanged save adds no step. Restore checks the previous state and verifies loaded bytes. A failed check preserves the project. Without a usable stream, capture and verified restart are unavailable.
- **Offline.** Each attempt needs separate approval. Velto requires [clap.render](https://github.com/free-audio/clap/blob/main/include/clap/ext/render.h) and an accepted offline mode. A missing extension, hard realtime requirement or refusal fails the attempt.

```json
{"op":"control_plugin_host","revision":42,"action":"save_state","instance":"fx","generation":7}
```

## Route auxiliary buses and recover a failed group

In **Mixer**, open **Sends and inserts** on the sending track’s channel. Routing ports stay visible at the bottom. In a short Mixer, scroll the channel to reach its output selector. Each send has one source and one destination. Select **Auxiliary output** to tap a placed insert before the remaining inserts and the fader. Use a track for a return or choose a sidechain on another insert. Multiple sends to one input sum there. Use the [routing commands](guide.md) to preview, commit or undo these edits.

- **Read the layout.** In `list_plugin_hosts.hosts[].instances[]`, `audio_inputs` and `audio_outputs` count buses, including bus 0 for the main path where present. Each auxiliary number must be positive and less than its direction’s count. For actual wiring, request `get_context` with `fields:["graph"]` and check `input_bus` and `output_bus` on the edges. The [sidechain selector](../ui/src/patchbay/sidechains.rs) excludes shared instruments. **Offline input** reserves a connection without loading a plug-in. Velto checks edits against known running or failed group layouts and verifies the native layout at launch.
- **Use just the first and last pairs.** Suppose the VST2 instrument in insert `drums` declares 64 output channels. Its 32 buses include the main pair (channels 1–2) on the owner track. For channels 63–64, select `drums:31` as the send source. For a shared instrument, assign OUT 32 to the second part instead. **Apply parts** creates that send. Leave buses 1–30 unwired. Only one auxiliary return crosses the worker boundary.
- **Check VST3 negotiation.** The [bridge](../engine/src/plugins/host/native/bus_plan.h) checks each audio bus’s declaration (1–64 channels with a matching speaker arrangement). The main path and selected buses must negotiate stereo and cannot carry control voltage. Unselected buses retain their arrangements and stay inactive. A VST3 instrument needs zero audio inputs and an event input. Only the first event input is active. Use its declared channels, up to 16. Event outputs stay inactive.
- **If launch fails**, read `error`. For an unavailable input or output, check the direction and number against the current layout. For a VST3 declaration, stereo negotiation or activation error, check the plug-in’s bus types and arrangements.
- **If storage runs out**, check which budget failed. For a shared mapping over 64 MiB per worker, connect fewer distinct buses. Each instance has a separate 64 MiB budget for VST2 pin buffers and pointer tables, CLAP auxiliary port data and buffers, or the VST3 bus plan. Unwired native ports still cost space. For a native budget error, choose a smaller declared layout.
- Changing the set of connected buses stops the affected group. Request a new launch after the edit or undo. Changing gain or reconnecting a source to the same active inlet keeps the worker. Auxiliary returns stay silent when the device is bypassed, absent or failed. Main effects retain aligned dry signal on failure. Instruments remain silent. Other groups keep their own grants.
- For a failed group, check `failed[].restartable` and choose **Restart group…** or send `restart` for one member with the displayed `generation`. The engine rechecks group membership, placement, the original module path, fingerprint, class and current checkpoint. The replacement needs a new generation, the same layout and verified state readback. For VST2, the raw channel counts and instrument role must also match. A change from one to two channels still uses one bus and fails this check. A refusal, stale request, missing stream or failed handshake leaves the fallback in place. **Stop group** discards it and cancels a pending restart.
- Recovery uses the current saved component and any saved controller, or restores and verifies the original startup snapshot when no state has been saved. A private in-memory copy keeps the first gesture undoable across restart. Initial snapshots are limited to 256 MiB per group. Unsaved changes, editor grants, key matches and processing queues do not transfer. A device without a verified checkpoint requires a deliberate stop and new start. No automatic retries run.

### Read routing capabilities

Use `list_capabilities` to discover the [routing contract](../engine/src/automation/mod.rs). Use `list_plugin_hosts` for the layout of a running instance.

| Field | Meaning |
| --- | --- |
| `plugin_hosts.formats.<format>` | `dynamic_buses: true` means counts depend on the instance. The `bus_layout` values are `vst2_pin_pairs`, `vst3_negotiated_buses` and `clap_audio_ports`. VST2 reports `final_unpaired_pin: "mono"`. |
| `plugin_hosts.formats.clap` | `main: "stereo_f32"` describes the host path. `native_audio_channels_per_port: [1, 2]` describes the plug-in. The `notes` value is `first_compatible_clap_note_or_midi1_input_for_instruments`. |
| `plugin_hosts.routing` | `auxiliary_address: "positive_u32"` describes the number syntax. `transport: "routed_buses_only"` means only connected auxiliaries cross the worker boundary. With `realtime_budget: "host_validated"`, the host can reject valid selections that need too much storage. |
| `plugin_devices.instrument_parts` | `output: "positive_u32"` and `owner_output: 1` describe OUT numbering. `channels: 16` limits distinct MIDI channels. |

## Diagnose an individual VST3 instance

In **Inspector → Plug-in devices**, check the instance, host generation, failing stage and hexadecimal flags. Each item in the `diagnostics[]` array returned by `list_plugin_hosts` gives the `track`, `instance`, `generation`, `class_id`, `fingerprint`, `stage`, `reason`, `flags` and an English `message`. The `flags` value combines the requested change bits. Zero means no change bits were recorded. If a restart fails before admission, `generation` identifies the failed attempt and `retry_of` identifies the original checkpoint group. For another attempt, use the generation in `failed[]`. Otherwise `retry_of` is null. The separate `format_diagnostics` field reports host availability by format. Diagnostics confer no authority. A startup failure can leave no recoverable group.

For a title change alone, the host refreshes names by parameter ID and preserves startup values. Timing and bus notifications trigger a check. The worker continues if it can verify the original configuration. If latency or tail length changes, routing cannot be verified, parameter mappings change, unknown flags arrive or the plug-in requests a reload, check connections, automation and the last saved state. Use **Restart group…** only for a restartable failed group. Restarting can lose unsaved sounds. The host does not retry automatically. An older generic failure cannot identify the original change flags.

## Build the optional bridge

The [launcher](../tools/Velto-Bridge.ps1) and [x64 bridge check](../engine/src/plugins/host/bridge.rs) require four named exports for ABI 9, even without a visible editor. The DLL must export `velto_vst3_api`, `velto_vst3_abi_9`, `velto_vst3_editor_window_v2` and `velto_vst3_editor_scale_v1`. The [worker](../engine/src/plugins/host/native.rs) also validates the loaded API table. The scale entry point is mandatory in the bridge. A vendor editor can lack scaling support and still run embedded.

**Rebuild and redeploy older bridges** using the current sources. The 24-byte note record now carries a voice slot, an attack ID and expression values. A size check alone cannot detect the old layout. Deploy the matching engine and worker together. Before opening shared memory, the worker checks for IPC 22 and the exact mapping size.

Ordinary Cargo builds require no SDK. By default, `Start-Velto.ps1` checks for a matching `velto_vst3.dll` and `VST3-SDK-LICENSE.txt` beside the Cargo-built engine. It checks the x64 image and required exports without loading the DLL. Only the worker loads it. The launcher can reuse a valid pair without the SDK. When building the bridge, the launcher uses an explicit `$env:VST3_SDK` first. If unset, the shared SDK location is `$env:LOCALAPPDATA\Velto\SDKs\vst3sdk-3.8.1-build-84`.

The launcher packages the pair with the matching programs and any supported local MSVC runtime DLLs in `target/use`. If it cannot prepare the bridge, it warns and publishes without the pair. VST2 and CLAP remain available. `-UseExisting` verifies the existing package and skips bridge setup. To add or update the bridge, rerun the original command without that switch.

To build from source, use MSVC x64 and CMake 3.25 or newer. Run the installer once from the Velto repository root. New worktrees can reuse this installation. Attach only Velto to each new workspace and leave the external SDK out of its repository list.

```powershell
.\tools\Install-VeltoVst3Sdk.ps1
```

If you already have the SDK locally, use the following command instead for an offline copy. It copies the pinned Git revisions and leaves the original SDK in place.

```powershell
.\tools\Install-VeltoVst3Sdk.ps1 -Source .\target\vst3sdk
```

Only the SDK root and four submodules (`base`, `cmake`, `pluginterfaces` and `public.sdk`) are needed. Skip `doc`, `tutorials` and `vstgui4`. The [CMake project](../engine/src/plugins/host/native/CMakeLists.txt) checks all five revisions. The launcher can now build the bridge automatically.

For a manual build, use an unused build directory and install beside the matching engine in `target/debug`. The first line selects the shared default. Skip it if you already set `$env:VST3_SDK` to another verified installation.

```powershell
$env:VST3_SDK = Join-Path $env:LOCALAPPDATA "Velto/SDKs/vst3sdk-3.8.1-build-84"
cmake -S engine/src/plugins/host/native -B target/vst3build -A x64 "-DVST3_SDK=$($env:VST3_SDK -replace '\\','/')"
cmake --build target/vst3build --config Release --target velto_vst3 -j 1
cmake --install target/vst3build --config Release --prefix target/debug
```

The Rust [control tests](../engine/src/plugins/host/ipc/tests.rs) use a dedicated test child with the native loader and processing thread compiled out. The [pointer tests](../engine/src/plugins/host/worker/pointer.rs) simulate taps, capture loss and timeouts. The [geometry tests](../ui/src/wrapper/geometry/tests.rs) simulate movement, occlusion and scrolling. A successful build or handshake does not establish plugin compatibility, measured deadlines, output quality or editor behavior on real displays.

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

For VST3, the Rust worker calls a versioned C function table. Pass structure sizes, fixed-width counts, opaque local handles and caller-owned spans with explicit capacities and lifetimes. Keep SDK pointers, allocation, reference counting and exception handling in C++. Return status codes and bounded diagnostics. Validate layouts on both sides. Never send handles, pointers or C++ objects as wire data.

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

Use the project identity model for built-in and third-party devices. A type is identified by format and processor class ID. A placed instance keeps its ID on moves and gets a new one on copy. Chain indices, paths and worker generations are transient. Store opaque component and controller snapshots as immutable project-relative resources outside the [4 MiB text limit](../engine/src/format.rs). Keep references alive across undo, templates, copies, missing plugins and queued exports. For VST3, restore component state, pass it to [the controller](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IEditController.html) via `setComponentState`, then restore its own saved state when present.

Map instance ID and native [ParamID](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ParameterInfo.html) into the common parameter interface. Preserve normalized values in [0, 1], native display text, units, steps, read-only and automation flags. Route native gestures and built-in controls through the same revision-checked [session edits](../engine/src/session.rs), grouping a committed gesture into one undo step. Suppress feedback echoes. Expose permitted operations through the [command catalog](../engine/src/api.rs) for panels, GUI, CLI, MCP and scripts. Ship generic controls and recovery actions in the application.

On the worker UI thread, create a floating per-monitor DPI-aware window. Check `kPlatformTypeHWND`, set the frame and attach [IPlugView](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugView.html) to a local HWND. Pump messages and forward focus changes. Respect resize constraints and answer a changed `resizeView` with `onSize` in the same call stack. Windows view rectangles use physical pixels. At attachment and on a separate window’s [WM_DPICHANGED](https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged), offer [content scaling](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugViewContentScaleSupport.html) at `DPI / 96`. For an embedded view, use the desktop DPI in `DPI / 96 × scale`. Honor a synchronous `resizeView` during negotiation. Otherwise read the accepted size from the view. Apply DPI scaling only once. On close, call `removed`, detach the frame and release the view. Keep generic controls available if the view fails.

## Align time, routing and exports

The [time map](../protocol/src/time_map.rs) accumulates quarter notes across meters. One bar of 6/8 adds three quarters. [Scheduling](../engine/src/audio/graph/hosted.rs) splits at rounded tempo and meter changes, loop wraps and input boundaries. Each processor gets a [ProcessContext](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ProcessContext.html) at its first input frame, accounting for routed delay and earlier processors. Tempo ramps use the instantaneous BPM at that frame. Note positions use the integrated map at the event frame. Cycle bounds and bar starts use quarters.

For a running instance, query `parameters` by `instance_id`. A native row such as `plugin:fx:vst3_42` identifies the standard ParamID, separate from offline adapter keys. `get_parameter` reads the normalized startup value or the curve at a supplied beat. Edit the lane with `edit_curves` in the normal revision and undo order. Scripts need `plugins.read` with `project.read` for the metadata and `plugins.write` with `project.write` for edits. No curve grants execution. Missing or non-automatable IDs reject the plan.

[Lane preparation](../engine/src/plugins/host/schedule.rs) resolves shared axes and transforms before the callback. Boundaries, holds and returns to the startup value use absolute frame rounding. Curved spans are approximated with linear segments. A plan allows 500,000 prepared points and each worker allows 32 automated parameters. Packets hold 256 changes. Dense packets split into shorter fragments. Scheduled values take precedence over editor gestures at the same offset. Native input queues are preallocated. Controller enumeration accepts up to 4,096 parameters per device within the 1 MiB handshake limit.

Each live worker adds 1,024 frames once to the summed native latency. The normal routing limits still apply. `tail_frames` on an instance reports the native tail, with 4294967295 meaning infinite. Live tails add in series and take the longest parallel path, capped at 30 seconds. A reported layout or latency change invalidates the worker. Recovery requires a new launch.

The [export queue](../engine/src/exports.rs) checks each mix and stem against the original mute, solo and routing settings. Required enabled devices must be pinned and discovered. A stem fed only by an auxiliary return includes the path to that insert and its keys, excluding later processors and their separate keys. A direct local GUI or CLI call with `request_plugin_hosts: true` requests a prompt per chain per output attempt. The batch can pin up to 32 chains and 256 MiB of state resources. Every retry needs new permission. Live grants, mappings and editor gestures stay out of exports. A refusal, missing resource, unprepared media source or unsupported processor fails explicitly.

The [offline worker](../engine/src/plugins/host/offline.rs) rechecks the fingerprint and restores the frozen state. It reports offline processing to VST2 and uses `kOffline` for VST3 or `CLAP_RENDER_OFFLINE` for CLAP. Each fragment waits up to two seconds for its matching reply, with cancellation. This path adds no live pipeline delay. The writer primes and trims native and routing latency before counting output frames. Batch `tail_frames` adds a fixed zero to 30 seconds of drain to all outputs, including stems with no reported tail. Zero preserves the requested duration. Faults and stale replies prevent publication. No existing file is overwritten.

## Build and distribution

Pin [SDK 3.8.1 build 84](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/README.md) and the four required submodule revisions. Supply the verified SDK root when building the optional bridge. With [CMake 3.25 or newer](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/CMakeLists.txt), link `sdk_hosting` into the bridge, disable examples and VSTGUI, and match MSVC x64, runtime and configuration to the Rust target. Keep normal builds SDK-free. Package matching worker and protocol versions. Other platforms need their own module loaders, window integration and checks. There is no x86 bridge.

**Keep this VST2 host build local. Do not distribute its binaries.** The independent Rust implementation uses public interoperability information and includes no Steinberg VST2 SDK files or headers. According to the [Steinberg licensing FAQ](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Licensing.html), distributing VST2 host or plug-in binaries requires a VST2 agreement signed before October 2018. The VST3 SDK license grants no such rights.

The [VST3 SDK license](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/LICENSE.txt) is MIT. Retain copyright and license notices for distributed copies or substantial portions. Check trademark rules separately. [plughost and its helper](https://github.com/emulette/plughost/blob/v0.7.0/README.md) require matching versions, Rust 1.92 or newer and a choice of MIT or Apache-2.0. Include applicable SDK header and dependency notices when distributing the helper. Neither route supplies rights to distribute third-party plugins.

## Reproduce the control check

Run from the repository root with Python 3.10 or newer. The [probe](../tools/vst_contract.py) and [tests](../tools/vst_contract_tests.py) use the standard library.

```powershell
python -B tools/vst_contract.py
python -B -m unittest discover -s tools -p vst_contract_tests.py -v
```

The probe uses two successive Python processes with private pipes. A 28-byte echo token contains `VCT1` and three little-endian unsigned 64-bit fields for scope, generation and sequence. Sequence zero acknowledges startup. The first worker withholds its next reply. At the 50 ms deadline the gate invalidates that generation. After one restart, replaying the old token must fail even though sequence numbers repeat. Only the current echo completes the request. A failed check exits unsuccessfully.

The tests inject time and approval decisions. They check the exact deadline, broken pipes, stale exits, duplicates, malformed frames, revocation and the one-restart limit. These are probe settings. The check establishes no plugin compatibility or realtime guarantees. Real state round trips, shared-memory ordering and timing during processing, editor behavior across monitors, actual latency, audio and exports remain unverified.

## Scope of the Windows checks

The Windows x64 build included the engine, desktop, local transport, protocol and the [nested benchmark example](../engine/examples/benchmark.rs). The example was only compiled. The isolated test run passed 48 engine checks with synthetic state, four local mailbox checks, two trace protocol checks and 26 desktop checks. It included [worker checkout](postmortem/f8ca4df1-5e41-4e98-b1e3-a37905559b10-worker-checkout.md), [late ARA cancellation](postmortem/9fed7934-9834-475b-b854-aba404a546fc-ara-trust-cancellation.md) and [desktop access to local trust](postmortem/4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.md).

These checks used temporary settings and simulated decisions. Native dialogs, real account storage, third-party code, device I/O, live playback, export and process startup performance remain unverified.
