# Recording MIDI notes and controls

English | [中文](midi-recording.zh.md)

## Record from the desktop

In **Settings**, check **MIDI ports and Learn** for your controller. The desktop launched and verified by the engine [discovers and reconnects inputs](midi-ports.md) without startup flags. If your input is still disconnected, check its ID and routes, then click **Connect**. Connecting an input never starts or resumes a take. You can record the computer keyboard without a MIDI port.

1. Select a clip and open **Record MIDI** in the status bar. Check the track, clip and zero-based start beat. The start follows the playhead inside the selected clip. Otherwise it uses the clip start. This independent clock is the default.
2. Arm one placement per track at that beat. For the internal [keyboard](guide.md), only messages routed to armed tracks are saved. Alternatively, pick one connected MIDI input to capture its messages before routing on every armed track. Selecting a different track while playing leaves the recording destinations unchanged. For silent capture, clear all input destinations, including **Selected track**, and click **Apply routes** before starting.
3. Set **Count-in (beats)** and optionally enable **Follow playback and loops** with the playhead inside every armed clip. Choose **Start and keep existing notes** or **Start and replace same-pitch overlaps**. In follow mode, start playback if stopped. Perform when the countdown ends. The engine records notes, chords, CC, pitch bend and channel pressure. Scheduled notes, program changes and keys already down at the start are excluded.
4. **Stop and save** ends held notes and saves one transaction across all armed tracks. **Cancel** discards the take. Ordinary performance, empty takes and cancellation leave the file, revision and undo history unchanged.

A focus loss sends a window panic that ends that window's held notes. Other windows on the same connection keep their own triggers. Losing the client connection discards the open take. A project change, loss of the recording input or a route change that reopens its stream invalidates the take. Even after automatic reconnection, cancel the invalid take, check the input and start again from a fresh snapshot.

## Choose the clock

- **Independent.** A visual count-in runs before the chosen beat without moving the playhead. Its duration follows the preceding project beats through tempo and meter changes. Before beat zero it uses the initial tempo and meter. For example, four beats at the start of a 120 BPM, 4/4 project take two seconds. Earlier input is ignored.
- **Follow playback and loops.** The engine reads the reported playhead and loop pass for each input. Timing follows engine reports, so several messages can share a position. The count-in advances with playback, including across loop wraps. To enter on beat 4 after two beats, arm at beat 2. Pausing suspends the countdown and input. Seeking or editing the active loop does not spend any remaining beats.
- **Jump or stop.** A seek, active loop change or pause ends held notes and releases held keyboard controls at the old position. Press again to resume them. Transport Stop and project end freeze the take at its last position. Choose **Stop and save** or **Cancel**. Neither action controls playback. Losing the output during a following take invalidates it.
- **Loop passes.** A held note splits at each loop end and resumes at the loop start. Each pass contributes separate notes, clipped to each armed placement. CC, bend and pressure messages fold onto their actual beats in one lane per target. No extra messages are inserted at wraps. The last message at a shared beat wins and the earlier messages retain their order. Both overlap modes keep all new passes. Cancel during the countdown or later to discard everything.

## Use a persistent connection

Discover `midi_recording` through `describe` or `midi.recording` through `describe_action`. Use one WebSocket for the take and its [live MIDI messages](guide.md). The MCP bridge keeps that connection for the stdio session. Each connection can have one active take, up to eight per session.

| Action | Fields and result |
| --- | --- |
| `start` | Supply `project_id` from `get_context.project.id` or `get.document.project.id`, the matching `revision`, `targets` and either a project `beat` or `follow_transport: true`. Both modes accept `count_in_beats` from 0 to 32 (default 0). Each target pairs a distinct `track` ID with a `clip_uid` containing that beat. The reply includes `take_id`, `started_us` and the stable `project_id`. A file path is rejected. |
| `status` | No other fields. Returns `active` and, when active, the take, destinations, `input_port`, `stream`, counts (`messages`, `notes`, `controls`) and any capture error. Check `follow_transport`, `current_beat`, `count_in_beats`, `count_in_remaining`, `waiting` for playback and `ready` for a frozen take. |
| `stop` | Supply `take_id`, the original `project_id` and `revision`. Returns the note count `recorded`, control event count `controls`, `changed` and `revision`. |
| `cancel` | Supply only `take_id` with the action. No project edit. |
| `commit` | Supply `project_id`, `revision`, `targets`, `beat`, ordered `events` and duration in `time_us`. Both duration and event times include the optional count-in. Optional `loop_range` uses half-open project beats containing `beat`, for example `{"start":0,"end":4}`. This operation ignores the live transport and opens no device. |

With `follow_transport: true`, omit `beat` and every `time_us`, including on input and stop. For independent keyboard takes omit `time_us` throughout to use the engine clock, or send monotonic microseconds on start, every input and stop. The desktop timestamps independent inputs before queueing. Elapsed time starts after the count-in. The engine converts each endpoint separately with `Project.beat_at_seconds(Project.seconds_at(beat) + elapsed_seconds)`. It clips notes at the destination end and drops empty intervals. A repeated press on a held trigger is ignored. Separate triggers can overlap at the same pitch.

Only `start` accepts `input_port`. Use the exact ID of a connected input from `list_midi_ports`. In a direct session, [share that input at startup](midi-ports.md) with `-MidiPorts` or `--allow-midi ID` for clients outside the verified desktop. Audio recording permission does not grant MIDI access. In a managed session, only the verified desktop can call `midi_recording`. It needs project-wide `devices` access for status and cancellation. Starting, stopping or committing a take also requires project-wide `edit`.

The input stream belongs to one take until stop, cancellation or connection loss. Other sockets, typed source names and queued messages from before the start cannot join it. In independent mode the engine aligns the first callback to elapsed recording time and uses the original microsecond intervals thereafter. You can also supply start and stop `time_us` on the input stream's clock. Disconnection, rerouting, overflow or reversed timestamps invalidate the entire take.

Controls create separate [shared curves](guide.md) per track, channel and target, starting with the first value. Keyboard `sustain` writes CC64 at 127 and releases at 0. Held CC uses its `release_value`, and held bend and pressure return to zero. External input retains raw values. CC11 expression never changes written note velocity. Existing curve overlaps reject the take, including when replacing notes.

Set `overlap` on start or commit. The default `merge` keeps all notes. With `replace`, the engine removes whole existing notes of the same pitch that overlap a recorded interval. Touching endpoints do not overlap. New notes keep their independent releases. Only the target placements are edited, even when they share a pattern.

The engine checks the project ID, revision, valid source, disk contents and placement identities before accepting and committing a take. Invalid timestamps or an exceeded transaction budget reject the whole take. Each live or submitted take accepts 16,384 messages and up to 20,000 control events across destinations, including releases. The project point limit still applies. A transaction allows up to 8,192 edits, including one `edit_curves` per 64 control lanes and one deletion per placement that needs replacements. No partial edits are saved.

## Submit recorded messages

For the CLI, send the arguments without `op` to `velto-cli midi_recording -`. Replace the example project ID, revision and destinations with values from `get`. Supply at most 16,384 ordered messages with explicit track IDs and timestamps relative to zero. The following request records 250 ms of input after 50 ms of silence.

```json
{"op":"midi_recording","action":"commit","project_id":"PROJECT_ID","revision":123,"beat":0,"targets":[{"track":"keys","clip_uid":"keys:first"}],"time_us":400000,"events":[{"action":"cc","time_us":50000,"source":"trace","window":"main","trigger_id":"wheel","target":"keys","channel":1,"controller":1,"value":72},{"action":"note_on","time_us":50000,"source":"trace","window":"main","trigger_id":"p1","target":"keys","channel":1,"note":64,"velocity":90},{"action":"note_off","time_us":300000,"source":"trace","window":"main","trigger_id":"p1"}]}
```

Trusted Python actions can call `ctx.midi.record(project_id, targets, events, beat=0, duration_us=400000)`. Optional keywords include `count_in_beats`, `loop_range` and `overlap`. Supply `project.write`, `midi.write` and `actions.invoke` in the approved manifest. Reading `ctx.project.id` also requires `project.read`. A script can only commit its own messages at the invocation revision, separately from previews, other actions and edits. It cannot inspect or control a live take.
