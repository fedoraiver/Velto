# Audio devices and input monitoring

English | [中文](devices.zh.md)

[Documentation](README.md) · [User guide](guide.md) · [Automation](automation.md)

## Select devices and channels

1. In **Settings**, open **Audio devices**. **Refresh devices** scans the default CPAL host. On Windows, engines built with ASIO support can also load native drivers during this scan. Hover over a device in the list to distinguish identical names by ID. Expand **Supported formats** for channel counts, sample rates and buffer ranges.
2. Leave **System default** selected for output or choose a specific device. Input starts off. Selecting an input saves a preference without opening a microphone.
3. Choose **Automatic**, **Mono** or **Stereo** for each direction. Numbers start at 1. Stereo uses two distinct channels in left, right order. Automatic output uses channels 1 and 2 if available, otherwise channel 1. Automatic input uses channel 1. Mono input feeds both sides of the track. Mono output averages the stereo mix. Other output channels are silent.
4. Leave **Sample rate** and **Buffer size** unchecked for the driver defaults or enter Hz and frames. The same requests apply to both directions. Click **Apply devices**. A changed configuration stops playback, releases active streams and disarms input. **Revert** discards the draft. **Device defaults** followed by **Apply devices** clears the selections even when the devices are gone.

The engine opens output on demand for playback, live notes or monitoring. A missing named device never falls back to another device. Refresh the list and choose again. Driver support can change between selection and opening a stream.

## Use ASIO on Windows

WASAPI remains the default. For ASIO, use an engine built with the `asio` feature and the desktop launched and verified by that engine. **Refresh devices** can load installed ASIO drivers into the engine even before you choose a device.

1. Choose **Foreground mode**. Finish recording and save any pending take before disarming input. Stop playback, release held notes and wait for output to close. Check that `status.devices.input` and `status.devices.output` are both `null`.
2. Click **Refresh devices**. The engine scans ASIO only on a direct request from this desktop in foreground or real-time mode with both streams closed and the Velto device slot available to this session. In a managed session, the desktop also needs global device permission. A sleeping session returns `busy`.
3. Select the ASIO device explicitly. Use the full ID from the list. If you use ASIO in both directions, select the same driver. If no default rate is available, choose a supported rate in Hz. Apply the settings.
4. After restarting the engine, refresh again before playing or arming input. Saved IDs survive the restart. The ASIO list starts empty. If the device is missing, check the warnings and the driver before retrying.

If output stays open, check for **Real-time mode** or connected [MIDI ports](midi-ports.md). Disconnecting a MIDI input turns off automatic reconnection. Disconnecting a MIDI output removes it from live routes.

If another session holds the slot, the session is in the background or a stream is open, a successful request returns cached ASIO entries. Permitted CLI, MCP and script requests in direct sessions also use this cache. It can be empty or out of date.

### Build the optional backend

For a Windows x64 MSVC build, follow the [CPAL setup instructions](https://docs.rs/crate/cpal/0.18.2/source/README.md). In a fresh PowerShell session at the repository root, adjust the paths below. Point `CPAL_ASIO_DIR` to the SDK root containing `common` and `host/pc`. Without an explicit path the `asio-sys` 0.4.0 build script can try to download the SDK even when Cargo is offline.

With ASIO SDK 2.3.5, add the root to the include paths for both MSVC and bindgen. Use forward slashes and an SDK path without spaces for these flags.

```powershell
$env:CPAL_ASIO_DIR = 'D:/SDK/ASIOSDK'
$env:LIBCLANG_PATH = 'C:/Program Files/LLVM/bin'
$env:CXXFLAGS = "/I$env:CPAL_ASIO_DIR"
$env:BINDGEN_EXTRA_CLANG_ARGS = "-I$env:CPAL_ASIO_DIR"
cargo build --locked -p velto-engine -p velto-ui --bins --features velto-engine/asio
```

For a [direct session](guide.md), use the engine and GUI from this build directory. Follow the temporary project example in the guide. Skip its default workspace build, add `--desktop` to the engine command and skip the separate GUI command. The standard launcher builds with default features.

## Arm and monitor one track

The verified desktop can automatically connect a [MIDI keyboard](midi-ports.md). Playing it can open audio output. Connecting or restoring a MIDI input never arms a microphone or starts a recording.

When the engine launches and verifies the desktop, you can use its controls to arm, monitor and record input without startup flags. In a managed session, the desktop needs project-wide `devices` access to arm and monitor. Starting or saving a recording also requires project-wide `files` and `edit`. Starting Velto, opening a project or restoring a layout never opens the microphone. Scripts, action calls and other clients, including remote clients, do not inherit desktop access. The sharing switches below apply only to direct sessions. Track write permission alone grants no device access.

1. Apply an input selection, choose **Input track** and click **Arm input**. The operating system may also require permission. Arming opens one input stream. No audio is recorded or written to media.
2. Use headphones to avoid feedback. Enable **Monitor through track** to hear the selected input through that track's gain, pan, mute, solo, buses and master. The monitor also works with the transport stopped. It requires matching input and output sample rates. Choose a common rate if the defaults differ. Independent device clocks can drift.
3. Clear the monitor checkbox to keep the input ready without hearing it. Click **Disarm** in settings or on the status bar to close the input. Disarm before changing the target track.

Changing the selected track does not move an armed input. Arming applies only to the current session. Removing its track, changing device preferences or losing a stream disarms it. Disconnecting the desktop that armed it directly also disarms it. With monitoring permission alone, one-shot clients and scripts can leave the shared input armed after a request. Stopping playback leaves input armed.

## Record a take or punch into a range

1. In **Settings**, open **Audio devices** and arm the input, then close Settings. Set the playhead and open **Record audio** on the status bar.
2. Set **Count-in (beats)** and choose **Start at playhead**. To punch in, first set **Loop range** in **Inspector**, seek to or before its start and choose **Punch in loop range**. Loop playback can stay off. Velto discards frames before punch-in. At punch-out or project end, the take waits for your decision.
3. Choose **Stop and save** to keep the frames received so far, or **Cancel** to discard them. Both leave input armed. **Disarm and discard** also closes the input. When you save, Velto [prepares the take](guide.md) as a stereo 32-bit float WAV, creates a media reference and places a clip on the armed track. Overlapping clips stay intact. Undo removes the reference and clip together and keeps the file. In a managed session the take stays in the workspace until you save the `.veltopack`. In a direct session saving the take also saves all pending package changes. If publication fails after recording finishes, preserve the recovery WAV named in the error before importing it from an approved folder. Recordings stored in the package need no `--media-dir` grant. External media still require separate approval.

## Grant access to other clients

Audio permissions and [MIDI port sharing](midi-ports.md) are separate. Neither audio flag shares MIDI ports. Sharing a port with `-MidiPorts` or `--allow-midi ID` grants no microphone access and no control over the desktop's saved MIDI input preferences.

Use these optional [launcher](../tools/Start-Velto.ps1) or engine flags only if you trust **all clients** connected to this engine. The grant applies to this engine until it exits. Neither flag opens an input or starts a take.

| Launcher | Engine | What other clients can request |
| --- | --- | --- |
| `-AllowAudioInput` | `--allow-audio-input` | Arm and monitor input without recording. |
| `-AllowAudioRecording` | `--allow-audio-recording` | Arm, monitor and record input. |

Check `status.devices.input_allowed` and `recording_allowed` on the connection making the request. A client label, project, layout or preferences file cannot grant access. Scripts also need the permissions listed below. When `monitoring_shared` is true, clients with input access can change monitoring on the same armed track. This never transfers recording ownership.

### Record through the API

For the following requests, enable recording for the client and use one persistent connection for arming and the take. The desktop, MCP bridge and `velto-cli session` each keep one. Substitute the configured input, track, `document.project.id` and revision from `get`, then use the returned `take_id`. To discard instead of saving, send `cancel` with only the take ID.

```json
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys"}
{"op":"audio_recording","action":"start","project_id":"p_example","revision":42,"input":"IN_ID","track":"keys","beat":2,"count_in_beats":4,"punch":{"start":4,"end":8}}
{"op":"audio_recording","action":"status"}
{"op":"audio_recording","action":"stop","revision":42,"take_id":"take_example"}
```

- **Count-in.** On start, set `count_in_beats` to a whole number from 0 to 32. The default is 0. The status bar shows `count_in_remaining` while the engine discards input for the beats preceding `beat`. Before project beat zero it extends the initial tempo and meter. This visual countdown does not start playback. Cancel at any time to discard the take without an undo step.
- **Clock.** The first frame after the count-in anchors `beat`. The engine rounds absolute positions through the project time map at the input rate and keeps the half-open punch range. Omitting `punch` uses the interval from `beat` to project end. The range must contain at least one frame and fit a classic WAV under 4 GiB. Recording follows the input clock independently of playback, seeking and looping. There is no output latency or drift compensation.
- **Ownership.** Check `status.devices.recording_allowed`, `owns_input`, `recording` and `recording_error`. Any client can inspect progress. Disarming a private input requires the verified desktop. With an explicit input grant, clients can disarm for safety. Only the connection that directly armed the input can start, save or cancel the single take. Disconnecting it releases the input and discards the take. The `status` action reports `take` with the current beat, kept frame count, rate, range, `waiting` and `ready`, or null when idle.
- **Failures.** Losing input, a stalled stream, dropped frames, driver overruns, a write error or a changed project invalidate the take. You cannot save an empty take. Stop requires the original revision. An incorrect ID or revision cannot end a different take. A conflict before publication leaves no new media. If a failed save reports a recoverable WAV path, open **Media** in **Browser** to locate the file. Velto never replaces existing files.

## Use the public operations

The [CLI and MCP](guide.md) accept the same operations. Listing devices requires no input grant. While the desktop has a private input armed, other clients cannot disarm it or change the configuration that would close its stream. To arm and monitor with the third and fourth requests, use either audio flag above. Send these requests individually, substituting IDs from the first response and a valid track ID.

```json
{"op":"list_audio_devices"}
{"op":"configure_audio","settings":{"output":"OUT_ID","output_channels":[3,4],"input":"IN_ID","input_channels":[5],"sample_rate":48000,"buffer_frames":256}}
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys","monitor":false}
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys","monitor":true}
{"op":"set_audio_input","armed":false}
```

- `list_audio_devices` returns `outputs`, `inputs` and `warnings`. Each endpoint has an opaque `id`, `name`, `is_default`, `default_rate` and `formats`. Each format describes one combination of channels, sample format, inclusive rate range and buffer range in frames. A null range leaves the final buffer decision to the driver.
- `configure_audio` replaces the whole `settings.audio` object. Omitted fields return to their defaults. The engine checks the requested route, rate and buffer together against the available formats. Rates must fall between 1 and 768,000 Hz and buffers between 1 and 65,536 frames. Use `get_settings` before editing. The engine checks the settings file for conflicting writes. Errors leave the current configuration in place.
- `set_audio_input` requires the selected input ID and track ID when arming. Omit `monitor` to keep its current state, initially off. The reply contains `armed_track` and `monitoring`. None of these operations changes the project revision or undo history.

### Scripts and diagnostics

[Trusted scripts](packages.md) use `ctx.actions.invoke` with the corresponding `velto.` action ID. Each call requires `actions.invoke` and the grant below. Run one device action per job, separately from edits and previews. Read its response in the completed job's `devices` field. Access to `ctx.transport.devices` requires both `transport.read` and `devices.read`.

Changing or revoking the trusted manifest disarms any input a script has armed or controlled. A recording action needs a direct arm on the calling connection before the job starts. Script arming alone cannot grant that ownership. Read the result in the job's `recording` field.

| Action | Additional permission |
| --- | --- |
| `velto.list_audio_devices` | `devices.read` |
| `velto.configure_audio` | `devices.write` |
| `velto.set_audio_input` | `audio.input` and the engine startup flag for arming |
| `velto.audio_recording` | `audio.record`, `audio.input`, `devices.read`, `project.write`, `files.write` and the recording startup flag |

Inspect `status.devices` in `get`, `sync` or `status`. It includes the preferences, `input_allowed`, `armed_track`, `monitoring`, and active `input` and `output` details. For each stream, `requested_frames` is the requested buffer size and `callback_frames` is the latest callback size, which can vary. Windows also reports two values per stream. `buffer_frames` is the size reported by the stream at open. `timestamp_latency_ns` is the positive difference in nanoseconds between capture and callback on input or between callback and playback on output. Each direction is a separate estimate. Measuring round-trip latency requires a separate test. Unavailable values are `null`. `xruns` counts driver underruns or overruns. `monitor_drops` and `monitor_misses` count frames discarded when the queue fills and unavailable when it empties. Try a larger buffer if these counters keep rising.

Read `status.devices.input_error` for input failures, `status.audio_error` for output failures and `settings_error` for settings reload problems. A rejected call also returns a code such as `denied`, `invalid`, `busy`, `settings` or `audio`. Restore the device or correct the settings, then explicitly retry.
