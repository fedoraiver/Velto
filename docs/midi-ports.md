# MIDI ports

English | [中文](midi-ports.zh.md)

Velto can route live input from a controller or a [keyboard layer](keyboard.md) to tracks, MIDI outputs, or both. The desktop launched and verified by the engine discovers ports automatically and needs no startup flags to connect them or learn controls. Automatic connection pauses in background and sleeping sessions and while another project holds the real-time devices.

## Connect and route

With no saved inputs and no input connected, the desktop connects automatically only if it recognizes exactly one performance input by name, such as `KL Essential 61 mk3 MIDI` or `USB MIDI Keyboard`. Select a track and play. Each note goes to the track selected at key-down. Changing the selection leaves queued notes and their releases on the original track.

1. Check **Settings → MIDI ports and Learn**. If needed, click **Refresh**. For notes, choose the keyboard's MIDI input. The same device may also list a control surface or DIN input. If input names match, use the ID suffix to connect manually each time.
2. New inputs default to **Selected track**. Clear it to use a fixed track instead. You can check multiple tracks and outputs. Connect each output first and avoid targeting the same track twice. To monitor without forwarding, explicitly clear every destination, including **Selected track**. Click **Connect** or, for an open input, **Apply routes**. When you change routes, Velto releases held notes and opens a fresh input stream. If releasing a note closes a failed output that the new route needs, the command returns `invalid` and the input stays disconnected. Reconnect that output or remove it from the route before reconnecting the input.
3. For computer keys, open **Settings → Keyboard & Mouse**, choose a layer and expand **Layer settings → Route to tracks and MIDI outputs**. Layer destinations are desktop preferences. Reconnect saved outputs each session.

Monitoring and output-only routes do not open audio. A note targeting an internal track can open the audio device. There is no arrangement playback to MIDI ports. Connections, routes and incoming events leave project text, revision and undo history unchanged.

## Remember and reconnect inputs

After a successful connection or route change, the verified desktop saves the route in local settings if the input name is unique. **Reconnect automatically** is on by default for new entries. Once any entry exists, the desktop only reconnects saved inputs with this option enabled.

After a restart or when you plug a device back in, the desktop looks for exactly one input with the saved name, even if its ID changed. It restores the full route, including a monitor-only choice. If a fixed track is missing or an output is disconnected, the input stays disconnected. Reconnect the output or edit the destinations and connect manually.

Clear **Reconnect automatically** to keep the current connection and route without reopening the input later. **Disconnect** releases the input and turns off automatic reconnection while keeping the saved route. Connecting manually leaves that choice off until you check it again. If saving fails after a disconnect, the desktop still pauses reconnection for this session. Resolve the settings error and check the preference before restarting.

Disconnecting an output removes it from live routes. Reconnect and reselect it to resume forwarding on an open input. Each package session has its own port connections and input history. Check the routes again when the desktop restores inputs in the new project.

## Share selected ports with other clients

By default, scripts, action calls and other clients, including remote clients, cannot use the desktop's ports or read their events. To share specific ports for this engine run, use the optional `-MidiPorts` switch. In PowerShell, copy the factory Sketch package and start a direct session with a free port and separate settings. These sharing switches apply only to ordinary sessions. Managed participants have no device access, even with track write permission.

```powershell
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\assets\templates\Sketch.veltopack -Destination "$demo.veltopack"
.\tools\Start-Velto.ps1 -Project "$demo.veltopack" -Port 47353 -Settings "$demo.json" -MidiPorts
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

- `list_midi_ports` refreshes the ports available to this connection. The snapshot includes virtual port capabilities, `ports` and `error`. Each port has `id`, `name`, `direction`, `connected` and `targets`. Read the cached snapshot in `get.midi_ports` or `sync.midi_ports`. Even with `enabled: true`, the list can be empty. Only direct requests from the verified desktop have `desktop: true` and can see saved inputs in `remembered` (`name`, `targets`, `reconnect`).
- For a manual `connect_midi_port` request, only inputs accept `targets`. Omit it or pass `[]` to monitor. To follow the selection, pass `["selected_track"]` explicitly. You can connect before selecting a track. Select one before playing. Use up to 64 distinct track IDs, `selected_track` or connected output IDs. MIDI channels stay in the range 1–16 and pass through unchanged.
- `connect_midi_port.automatic` defaults to `false`. Only the verified desktop can request `true` for an input when `auto_connect` is true. The engine rechecks the session mode (`foreground` or `realtime`) and device availability. It preserves an active stream with identical targets and returns `busy` for a different route or unavailable real-time devices. Opening an input automatically requires a unique name.
- For an automatic connection, send `targets` explicitly. Use `["selected_track"]` for the sole recognized performance input on first use. For a saved input, match the enabled route exactly, including `[]` for monitoring. On `conflict`, refresh the inputs and check the current route.
- Only the verified desktop can call `remember_midi_input`. Supply the ID of an available, uniquely named input in `port`, its current `targets` and a boolean `reconnect`. To enable reconnection while disconnected, supply the previously saved targets. Up to 128 input preferences can be saved. The command returns the updated port snapshot. A settings write failure returns `settings`. Calling `disconnect_midi_port` alone closes the port without changing this preference.
- [Live messages](guide.md) and `midi.*` actions accept the same output IDs in `target` or `targets`. Hold and release on one persistent connection. Each press is limited to 64 pitch and destination combinations. Each output keeps up to 256 note and control entries.
- `denied` means this request lacks permission. `invalid` covers malformed routes, disconnected outputs and ambiguous input names during automatic connection. Capacity limits can also return `busy`. The engine validates all destinations before sending. A driver failure can occur after delivery has begun. Check `midi_port` errors and the port snapshot. Messages already sent to hardware cannot be recalled.

## Read incoming events

The desktop and other clients have separate event histories. Other clients see only shared inputs. Use cursors and stream numbers from the same history.

`read_midi_events` reads a separate history of the last 1,024 supported input events before routing, including monitored inputs. Each reader passes its own `since` cursor and a `limit` from 1 to 256 (default 128). Resume at the returned `cursor`. Read again while `more` is true. A stale cursor sets `truncated`. Discard assumptions about held keys after a gap.

Each event includes `sequence`, `port`, `stream`, `timestamp_us`, `channel`, `action` and the original MIDI 1.0 `bytes`. Compare microseconds only within one stream. Reconnecting changes the stream number. The engine accepts note on/off, CC 0–119, program change, pitch bend and channel pressure. Note On at zero velocity means Note Off. Incoming CC 120 and 123 clear only the source channel. Other channel-mode, system and polyphonic pressure messages are ignored. Reading the feed creates no bindings or edits. To [record](midi-recording.md), explicitly select one connected input when starting a take.

Use `sequence` to follow events across ports within one history. Each poll uses one cutoff for callback arrival times. The engine preserves each input’s queue order and compares the messages at the front of the queues by arrival time, breaking ties by port ID. A callback that has not yet queued its message when the engine checks that input can miss this poll.

`head` is the latest sequence at read time. For new events only, read once with `since: 0, limit: 1`, discard that page and use `head` as the next `since`. `streams` maps connected input IDs to current stream numbers. For live controls, process only events where `streams[event.port]` matches `event.stream`.

## Learn a controller

1. Check the connected input in **Settings → MIDI ports and Learn**. For control only, clear every destination and click **Apply routes** or **Connect**. Opening Settings pauses mappings. Normal input routes keep forwarding notes and controllers, including during learning.
2. Click **Learn control**. Wait for the prompt and press a key or move a knob. Velto captures the first new Note On or CC on a connected input. Check the device, channel (1–16) and note (0–127) or CC (0–119).
3. Choose an action and its arguments, or choose a **Track parameter** for a CC. Optionally select an active [keyboard layer](keyboard.md) and enter a [condition](studio.md). Click **Apply mapping** and close Settings.
4. Return here to uncheck **Enabled**, **Edit** a target, **Relearn** the source while editing, or **Remove** the row. Canceling a draft leaves the saved mapping alone. Mappings survive restarts in local settings and use the port ID. If the ID changes, relearn the source even if the input reconnects by name.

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

When the verified desktop disconnects, the engine closes ports that were not shared at startup. The engine checks open ports about every two seconds. A missing port, failed send or overflow of the 256-message input queue closes the affected connection. Cleanup attempts individual releases. A disconnected receiver may still need a local reset. With no open ports and automatic connection available, the desktop checks about every three seconds. If an input fails to reconnect, check the error and saved destinations, then click **Refresh** to retry.
