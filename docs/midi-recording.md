# Recording internal MIDI notes

English | [中文](midi-recording.zh.md)

## Record from the desktop

1. Select a clip and open **Record MIDI** in the status bar. Check the track, clip and zero-based start beat. The start follows the playhead inside the selected clip. Otherwise it uses the clip start. Recording runs independently of transport and loops.
2. Optionally arm a clip on each additional track at that beat. Use a [keyboard layer](guide.md) that routes notes to those tracks. Arming filters the destinations of incoming notes. It leaves the keyboard routing unchanged.
3. Choose **Start and keep existing notes** or **Start and replace same-pitch overlaps**. Perform after the recording indicator appears. The engine records note presses and chords, including velocity. It ignores controls, scheduled notes and keys already down at the start. Sustain affects monitoring only.
4. **Stop and save** ends held notes and saves one transaction across all armed tracks. **Cancel** discards the take. Ordinary performance, empty takes and cancellation leave the file, revision and undo history unchanged.

A focus loss sends a window panic that ends that window's held notes. Other windows on the same connection keep their own triggers. Disconnecting discards the open take. A project change invalidates it. Start again from a fresh snapshot.

## Use a persistent connection

Discover `midi_recording` through `describe` or `midi.recording` through `describe_action`. Use one WebSocket for the take and its [live MIDI messages](guide.md). The MCP bridge keeps that connection for the stdio session. Each connection can have one active take, up to eight per session.

| Action | Fields and result |
| --- | --- |
| `start` | Supply `project_id` from `get_context.project.id` or `get.document.project.id`, the matching `revision`, a project `beat` and `targets`. Each target pairs a distinct `track` ID with a `clip_uid` containing that beat. The reply includes `take_id` and `started_us`. |
| `status` | No other fields. Returns `active` and, when active, the take, destinations, note count and any capture error. |
| `stop` | Supply `take_id`, the original `project_id` and `revision`. Returns `recorded`, `changed` and the resulting `revision`. |
| `cancel` | Supply only `take_id` with the action. No project edit. |
| `commit` | Supply the start fields, a complete `events` list and duration in `time_us`. This works in one request without opening a device. |

For live takes omit `time_us` throughout to use the engine clock, or send monotonic microseconds on start, every input and stop. The desktop timestamps inputs before queueing. The engine converts each endpoint separately with `Project.beat_at_seconds(Project.seconds_at(beat) + elapsed_seconds)`. It clips notes at the destination end and drops empty intervals. A repeated press on a held trigger is ignored. Separate triggers can overlap at the same pitch.

Set `overlap` on start or commit. The default `merge` keeps all notes. With `replace`, the engine removes whole existing notes of the same pitch that overlap a recorded interval. Touching endpoints do not overlap. New notes keep their independent releases. Only the target placements are edited, even when they share a pattern.

The engine checks the project ID, revision, valid source, disk contents and placement identities before accepting and committing a take. Invalid timestamps or an exceeded transaction budget reject the whole take. A transaction allows up to 8,192 edits, including one deletion per placement that needs replacements. No partial edits are saved.

## Submit recorded messages

For the CLI, send the arguments without `op` to `velto midi_recording -`. Replace the example project ID, revision and destinations with values from `get`. Supply at most 16,384 ordered messages with explicit track IDs and timestamps relative to zero. The following request records 250 ms of input after 50 ms of silence.

```json
{"op":"midi_recording","action":"commit","project_id":"PROJECT_ID","revision":123,"beat":0,"targets":[{"track":"keys","clip_uid":"keys:first"}],"time_us":400000,"events":[{"action":"note_on","time_us":50000,"source":"trace","window":"main","trigger_id":"p1","target":"keys","channel":1,"note":64,"velocity":90},{"action":"note_off","time_us":300000,"source":"trace","window":"main","trigger_id":"p1"}]}
```

Trusted Python actions can call `ctx.midi.record(project_id, targets, events, beat=0, duration_us=400000)`. Supply `project.write`, `midi.write` and `actions.invoke` in the approved manifest. Reading `ctx.project.id` also requires `project.read`. A script can only commit its own messages at the invocation revision, separately from previews, other actions and edits. It cannot inspect or control a live take.
