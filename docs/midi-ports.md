# MIDI ports

English | [中文](midi-ports.zh.md)

Velto can route live input from a controller or a [keyboard layer](keyboard.md) to tracks, MIDI outputs, or both. Ports are optional. With the default launch, the engine never scans for MIDI devices. Internal controls still work.

## Approve ports locally

In PowerShell, start with a project copy and its own settings file.

```powershell
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination "$demo.velto"
.\tools\Start-Velto.ps1 -Project "$demo.velto" -Settings "$demo.json" -MidiPorts
```

The terminal lists each input and output separately. Enter the numbers you want, separated by spaces, or press Enter to allow none. Approve at most 32 ports. **All clients of this engine, including MCP, can connect approved ports, read input events and send to approved outputs.** Only allow devices you intend to share. A project, layout, binding, script or API request cannot add an approval.

For a manual launch, run `velto-engine --list-midi-ports` locally to print a JSON array and exit. Copy exact IDs into separate `--allow-midi ID` arguments on the [engine command line](guide.md). The ID includes the direction and a digest of the backend address and name. Renaming a device or changing its system address can change its ID. Check it again after changing drivers. Restart without that ID to revoke access. Disconnecting closes the port but keeps the approval for this process.

**Virtual ports** work when the OS exposes them to the MIDI backend. On Windows the WinRT backend needs an existing visible endpoint provided by the system, an application or a virtual MIDI driver. Velto reports `os_virtual_ports: true` and `create_virtual_port: false`. Create any needed cable separately. Avoid routing an input back to the same cable, including through another application.

## Connect and route

1. Open **Settings → MIDI ports**. Click **Refresh** after attaching a device. Check the ID suffix if two names match. Connect the desired outputs first.
2. For an input, check tracks and connected outputs, then click **Connect**. Leave all boxes clear to monitor without forwarding. **Apply routes** releases the old input and opens a fresh stream. **Selected track** follows the selection on each press. Avoid selecting the same track twice.
3. For computer keys, open **Settings → Keyboard & Layers**, choose a layer and expand **Layer settings → Route to tracks and MIDI outputs**. Layer destinations are desktop preferences. A saved output ID still requires local approval and a connection each time.
4. Click **Disconnect** before shutting down. Closing an input releases that source. Closing an output removes it from input routes. Reconnect and reselect it to resume. Switching projects closes all ports and clears input history. Connections, routes and incoming events leave project text, revision and undo history unchanged.

Monitoring and output-only routes do not open audio. A note targeting an internal track can open the audio device. There is no arrangement playback to MIDI ports.

## Shared commands

Send each object separately over the [session API](guide.md). Replace the placeholder IDs with approved IDs from the first reply. The command palette, CLI and MCP discover these operations through `describe`.

```json
{"op":"list_midi_ports"}
{"op":"connect_midi_port","port":"<output-id>"}
{"op":"connect_midi_port","port":"<input-id>","targets":["keys","pad","<output-id>"]}
{"op":"read_midi_events","since":0,"limit":32}
{"op":"disconnect_midi_port","port":"<input-id>"}
{"op":"disconnect_midi_port","port":"<output-id>"}
```

- `list_midi_ports` refreshes the approved devices and returns `enabled`, virtual port capabilities, `ports` and `error`. Each port has `id`, `name`, `direction`, `connected` and `targets`. The same cached snapshot is in `get.midi_ports` and `sync.midi_ports`. An enabled session may have no available devices.
- For `connect_midi_port`, only inputs accept `targets`. Omit it or pass `[]` to monitor. Use up to 64 distinct track IDs, `selected_track` or connected output IDs. MIDI channels stay in the range 1–16 and pass through unchanged.
- [Live messages](guide.md) and `midi.*` actions accept the same output IDs in `target` or `targets`. Hold and release on one persistent connection. Each press is limited to 64 pitch and destination combinations. Each output keeps up to 256 note and control entries.
- `denied` means the port lacks local approval. `invalid` covers malformed routes and disconnected outputs. `busy` indicates a capacity limit. The engine validates all destinations before sending. A driver failure can occur after delivery has begun. Check `midi_port` errors and the port snapshot. Messages already sent to hardware cannot be recalled.

## Read incoming events

`read_midi_events` reads a separate history of the last 1,024 supported input events before routing, including monitored inputs. Each reader passes its own `since` cursor and a `limit` from 1 to 256 (default 128). Resume at the returned `cursor`. Read again while `more` is true. A stale cursor sets `truncated`. Discard assumptions about held keys after a gap.

Each event includes `sequence`, `port`, `stream`, `timestamp_us`, `channel`, `action` and the original MIDI 1.0 `bytes`. Compare microseconds only within one stream. Reconnecting changes the stream number. The engine accepts note on/off, CC 0–119, program change, pitch bend and channel pressure. Note On at zero velocity means Note Off. Incoming CC 120 and 123 clear only the source channel. Other channel-mode, system and polyphonic pressure messages are ignored. Reading the feed creates no bindings or edits. To [record](midi-recording.md), explicitly select one connected input when starting a take.

## Release and recovery

A socket owns its presses by source, window and trigger. A device has a separate owner per input and channel. A release follows the original destinations. Shared output keys on the same channel are released after the last owner lifts. The last active control value is restored when possible. MIDI receivers share channel state, including sustain. Use different channels for independent controllers. Channel-mode CCs cannot be sent to outputs. Programs and arbitrary controllers have no universal reset value.

The engine checks open ports about every two seconds. A missing port, failed send or overflow of the 256-message input queue closes the affected connection. Cleanup attempts individual releases. A disconnected receiver may still need a local reset. Refresh and reconnect explicitly. No device is reopened automatically.
