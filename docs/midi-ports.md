# MIDI ports

English | [中文](midi-ports.zh.md)

Velto can route live input from a controller or a [keyboard layer](keyboard.md) to tracks, MIDI outputs, or both. The desktop launched and verified by the engine can connect ports and learn controls without startup flags. Velto starts with no ports connected, even when you have saved mappings.

## Connect and route

1. Open **Settings → MIDI ports** and click **Refresh** to find devices. Check the ID suffix if two names match. Before routing to an output, click **Connect** next to it.
2. For an input, check tracks and connected outputs, then click **Connect**. Leave all boxes clear to monitor without forwarding. **Apply routes** releases the old input and opens a fresh stream. **Selected track** follows the selection on each press. Avoid selecting the same track twice.
3. For computer keys, open **Settings → Input**, choose a layer and expand **Layer settings → Route to tracks and MIDI outputs**. Layer destinations are desktop preferences. Reconnect saved outputs each session.
4. Click **Disconnect** before shutting down. Closing an input releases that source. Closing an output removes it from input routes. Reconnect and reselect it to resume. Switching projects closes all ports and clears input history. Connections, routes and incoming events leave project text, revision and undo history unchanged.

Monitoring and output-only routes do not open audio. A note targeting an internal track can open the audio device. There is no arrangement playback to MIDI ports.

## Share selected ports with other clients

By default, scripts, action calls and other clients, including remote clients, cannot use the desktop's ports or read their events. To share specific ports for this engine run, use the optional `-MidiPorts` switch. In PowerShell, start with a project copy and its own settings file. These sharing switches apply only to ordinary sessions. Managed participants have no device access, even with track write permission.

```powershell
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination "$demo.velto"
.\tools\Start-Velto.ps1 -Project "$demo.velto" -Settings "$demo.json" -MidiPorts
```

The terminal lists each input and output separately. Enter up to 32 port numbers separated by spaces, or press Enter to share none. **All clients of this engine, including MCP, can connect the selected ports, read events from shared inputs and send to shared outputs.** This selection neither connects ports nor limits which ports the verified desktop can use. A project, layout, binding, script or API request cannot add shared ports.

For a manual launch, run `velto-engine --list-midi-ports` locally to print a JSON array and exit. Copy exact IDs into separate `--allow-midi ID` arguments on the [engine command line](guide.md). The ID includes the direction and a digest of the backend address and name. Renaming a device or changing its system address can change its ID. Check it again after changing drivers. Restart without that ID to revoke access. Disconnecting closes the port but keeps the approval for this process.

**Virtual ports** work when the OS exposes them to the MIDI backend. On Windows the WinRT backend needs an existing visible endpoint provided by the system, an application or a virtual MIDI driver. Velto reports `os_virtual_ports: true` and `create_virtual_port: false`. Create any needed cable separately. Avoid routing an input back to the same cable, including through another application.

## Shared commands

Send each object separately over the [session API](guide.md). Replace the placeholder IDs with IDs from the first reply. The command palette, CLI and MCP discover these operations through `describe`.

```json
{"op":"list_midi_ports"}
{"op":"connect_midi_port","port":"<output-id>"}
{"op":"connect_midi_port","port":"<input-id>","targets":["keys","pad","<output-id>"]}
{"op":"read_midi_events","since":0,"limit":32}
{"op":"disconnect_midi_port","port":"<input-id>"}
{"op":"disconnect_midi_port","port":"<output-id>"}
```

- `list_midi_ports` refreshes the ports available to this connection and returns `enabled`, virtual port capabilities, `ports` and `error`. Each port has `id`, `name`, `direction`, `connected` and `targets`. The same cached snapshot is in `get.midi_ports` and `sync.midi_ports`. An enabled connection may have no available devices.
- For `connect_midi_port`, only inputs accept `targets`. Omit it or pass `[]` to monitor. Use up to 64 distinct track IDs, `selected_track` or connected output IDs. MIDI channels stay in the range 1–16 and pass through unchanged.
- [Live messages](guide.md) and `midi.*` actions accept the same output IDs in `target` or `targets`. Hold and release on one persistent connection. Each press is limited to 64 pitch and destination combinations. Each output keeps up to 256 note and control entries.
- `denied` means this request lacks access to the port. `invalid` covers malformed routes and disconnected outputs. `busy` indicates a capacity limit. The engine validates all destinations before sending. A driver failure can occur after delivery has begun. Check `midi_port` errors and the port snapshot. Messages already sent to hardware cannot be recalled.

## Read incoming events

The desktop and other clients have separate event histories. Other clients see only shared inputs. Use cursors and stream numbers from the same history.

`read_midi_events` reads a separate history of the last 1,024 supported input events before routing, including monitored inputs. Each reader passes its own `since` cursor and a `limit` from 1 to 256 (default 128). Resume at the returned `cursor`. Read again while `more` is true. A stale cursor sets `truncated`. Discard assumptions about held keys after a gap.

Each event includes `sequence`, `port`, `stream`, `timestamp_us`, `channel`, `action` and the original MIDI 1.0 `bytes`. Compare microseconds only within one stream. Reconnecting changes the stream number. The engine accepts note on/off, CC 0–119, program change, pitch bend and channel pressure. Note On at zero velocity means Note Off. Incoming CC 120 and 123 clear only the source channel. Other channel-mode, system and polyphonic pressure messages are ignored. Reading the feed creates no bindings or edits. To [record](midi-recording.md), explicitly select one connected input when starting a take.

`head` is the latest sequence at read time. For new events only, read once with `since: 0, limit: 1`, discard that page and use `head` as the next `since`. `streams` maps connected input IDs to current stream numbers. For live controls, process only events where `streams[event.port]` matches `event.stream`.

## Learn a controller

1. Connect an input in **Settings → MIDI ports**. Leave its targets empty for control only. Opening Settings pauses mappings. Normal input routes keep forwarding notes and controllers, including during learning.
2. Click **Learn control**. Wait for the prompt and press a key or move a knob. Velto captures the first new Note On or CC on a connected input. Check the device, channel (1–16) and note (0–127) or CC (0–119).
3. Choose an action and its arguments, or choose a **Track parameter** for a CC. Optionally select an active [keyboard layer](keyboard.md) and enter a [condition](studio.md). Click **Apply mapping** and close Settings.
4. Return here to uncheck **Enabled**, **Edit** a target, **Relearn** the source while editing, or **Remove** the row. Canceling a draft leaves the saved mapping alone. Mappings survive restarts in local settings. Reconnect the device each session.

**Action edges.** A note goes down at any positive velocity. A Note Off or zero-velocity Note On releases it. A CC goes down at or above its threshold (1–127, default 64) and releases below that value. Choose **Press** or **Release**. Repeated values on the same side do not retrigger. A release requires a matching eligible press. Each eligible mapping runs in list order. Use different layers or conditions to separate actions on one control. If one page would trigger more than 16 actions, Velto discards the batch and reports the overload.

**Editing with a knob.** CC values 0 and 127 select the two endpoints. Values between them interpolate linearly. Reverse the endpoints to invert the control. Choose gain (−90 to +12 dB) or pan (−1 to +1). Save the [project ID](guide.md) for a persistent target. The mapping follows the project ID and track address, independent of track order or selection. After 350 ms of inactivity the desktop submits the final base value through `set_parameter`. Overlapping controls commit together through `transaction` as one undo step. A revision change cancels pending edits. This does not write automation points or modulate a live voice.

**Focus and safety.** Dispatch requires a focused studio window outside text entry and dialogs. The binding and installed action conditions, current layer, action arguments and engine permissions apply. Unavailable actions stay inactive. Leaving the context cancels a pending release or edit. Focus loss, a missing or replaced input stream, channel panic, a history gap or a backlog beyond one 256-event page discards affected holds and pending edits without firing release actions. Learning never installs a script, approves a device or opens a port.

### Use the same mappings from a client

Read `get_settings` and preserve the other desktop fields when calling `set_settings`. Set `desktop.midi_bindings` to an array of up to 256 rows with unique IDs. Omit `enabled` for true, `layer` for any layer or `when` for no extra condition. Use `[]` to clear the list. Replace the input and project IDs in this example.

```json
[
  {
    "id": "pad",
    "source": {"port": "<input-id>", "channel": 2, "kind": "note", "number": 64},
    "layer": "piano",
    "when": "panel == mixer && !playing",
    "target": {"kind": "action", "command": "velto.fit", "args": {}, "edge": "release"}
  },
  {
    "id": "fader",
    "source": {"port": "<input-id>", "channel": 2, "kind": "cc", "number": 7},
    "target": {"kind": "parameter", "project": "<project-id>", "address": "track:keys:gain", "low": -48, "high": 0}
  }
]
```

For a CC action, set `target.threshold` and `target.edge` (`press` by default or `release`). Desktop commands take empty arguments. Use the installed action catalog for other arguments. Live MIDI and settings management are separate from learned actions. `list_capabilities.midi_learn` reports the supported kinds and limits. A headless client can read the event feed and call public operations itself. Saving a mapping alone starts no listener. MCP may preserve existing private action mappings unchanged. New or modified user action mappings require an action exposed to MCP.

## Release and recovery

A socket owns its presses by source, window and trigger. A device has a separate owner per input and channel. A release follows the original destinations. Shared output keys on the same channel are released after the last owner lifts. The last active control value is restored when possible. MIDI receivers share channel state, including sustain. Use different channels for independent controllers. Channel-mode CCs cannot be sent to outputs. Programs and arbitrary controllers have no universal reset value.

When the verified desktop disconnects, the engine closes ports that were not shared at startup. The engine checks open ports about every two seconds. A missing port, failed send or overflow of the 256-message input queue closes the affected connection. Cleanup attempts individual releases. A disconnected receiver may still need a local reset. Refresh and reconnect explicitly. No device is reopened automatically.
