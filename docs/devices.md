# Audio devices and input monitoring

English | [中文](devices.zh.md)

[Documentation](README.md) · [User guide](guide.md) · [Automation](automation.md)

## Select devices and channels

1. Open **Settings → Audio devices → Refresh devices**. The engine scans the default CPAL host on request. Hover over a device in the list to distinguish identical names by ID. Expand **Supported formats** for channel counts, sample rates and buffer ranges.
2. Leave **System default** selected for output or choose a specific device. Input starts off. Selecting an input saves a preference without opening a microphone.
3. Choose **Automatic**, **Mono** or **Stereo** for each direction. Numbers start at 1. Stereo uses two distinct channels in left, right order. Automatic output uses channels 1 and 2 if available, otherwise channel 1. Automatic input uses channel 1. Mono input feeds both sides of the track. Mono output averages the stereo mix. Other output channels are silent.
4. Leave **Sample rate** and **Buffer size** unchecked for the driver defaults or enter Hz and frames. The same requests apply to both directions. Click **Apply devices**. A changed configuration stops playback, releases active streams and disarms input. **Revert** discards the draft. **Device defaults** followed by **Apply devices** clears the selections even when the devices are gone.

The engine opens output on demand for playback, live notes or monitoring. A missing named device never falls back to another device. Refresh the list and choose again. Driver support can change between selection and opening a stream.

## Arm and monitor one track

Input is locked by default. To permit arming for this session, pass `-AllowAudioInput` to [Start-Velto.ps1](../tools/Start-Velto.ps1) or `--allow-audio-input` to the engine. The flag permits **any local API client** to request input. Use it only in a trusted session. The engine does not authenticate client labels. A project, layout or preferences file cannot grant this permission.

1. Apply an input selection, choose **Input track** and click **Arm input**. The operating system may also require permission. Arming opens one input stream. No audio is recorded or written to media.
2. Use headphones to avoid feedback. Enable **Monitor through track** to hear the selected input through that track's gain, pan, mute, solo, buses and master. The monitor also works with the transport stopped. It requires matching input and output sample rates. Choose a common rate if the defaults differ. Independent device clocks can drift.
3. Clear the monitor checkbox to keep the input ready without hearing it. Click **Disarm** in settings or on the status bar to close the input. Disarm before changing the target track.

Changing the selected track does not move an armed input. Removing its track, switching projects, changing device preferences or losing a stream disarms it. Disconnecting the desktop that armed it directly also disarms it. Commands from one-shot clients and scripts affect the shared session until disarmed, even after the request finishes. Stopping playback leaves input armed.

## Use the public operations

The [CLI and MCP](guide.md) accept the same operations. Send these requests individually, substituting IDs from the first response and a valid track ID. The fourth request enables monitoring.

```json
{"op":"list_audio_devices"}
{"op":"configure_audio","settings":{"output":"OUT_ID","output_channels":[3,4],"input":"IN_ID","input_channels":[5],"sample_rate":48000,"buffer_frames":256}}
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys","monitor":false}
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys","monitor":true}
{"op":"set_audio_input","armed":false}
```

- `list_audio_devices` returns `outputs`, `inputs` and `warnings`. Each endpoint has an opaque `id`, `name`, `is_default`, `default_rate` and `formats`. Each format describes one combination of channels, sample format, inclusive rate range and buffer range in frames. A null range leaves the final buffer decision to the driver.
- `configure_audio` replaces the whole `settings.audio` object. Omitted fields return to their defaults. The engine checks the requested route, rate and buffer together against the available formats. Limits are 1–768000 Hz and 1–65536 frames. Use `get_settings` before editing. The engine checks the settings file for conflicting writes. Errors leave the current configuration in place.
- `set_audio_input` requires the selected input ID and track ID when arming. Omit `monitor` to keep its current state, initially off. The reply contains `armed_track` and `monitoring`. None of these operations changes the project revision or undo history.

### Scripts and diagnostics

[Trusted scripts](packages.md) use `ctx.actions.invoke` with the corresponding `velto.` action ID. Each call requires `actions.invoke` and the grant below. Run one device action per job, separately from edits and previews. Read its response in the completed job's `devices` field. Access to `ctx.transport.devices` requires both `transport.read` and `devices.read`.

Changing or revoking the trusted manifest disarms any input a script has armed or controlled.

| Action | Additional permission |
| --- | --- |
| `velto.list_audio_devices` | `devices.read` |
| `velto.configure_audio` | `devices.write` |
| `velto.set_audio_input` | `audio.input` and the engine startup flag for arming |

Inspect `status.devices` in `get`, `sync` or `status`. It includes the preferences, `input_allowed`, `armed_track`, `monitoring`, and active `input` and `output` details. Compare `requested_frames` with the last observed `callback_frames`, which may vary. `xruns` counts driver underruns or overruns. `monitor_drops` and `monitor_misses` count frames discarded when the queue fills and unavailable when it empties. Try a larger buffer if these counters keep rising.

Read `status.devices.input_error` for input failures, `status.audio_error` for output failures and `settings_error` for settings reload problems. A rejected call also returns a code such as `denied`, `invalid`, `busy`, `settings` or `audio`. Restore the device or correct the settings, then explicitly retry.
