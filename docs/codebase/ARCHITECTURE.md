# How the engine runs a project

English | [中文](ARCHITECTURE.zh.md)

[Documentation](../README.md) · [Module map](STRUCTURE.md) · [Client connections](INTEGRATIONS.md)

One engine process owns one open project. Connection threads can receive requests concurrently. The engine's control loop executes them against a single `Session`, so all clients observe the same edit order. Separate threads watch the project and settings files. The audio callback runs independently when a stream is open.

The [desktop app](../../ui/src/main.rs) runs egui in an eframe window. A background worker keeps the WebSocket connection open and polls `sync`. Each window draws its own controls from the latest snapshot. Multiple windows, the CLI, and MCP can all work with the same session.

## Which state belongs where?

| State | Owner and contents | When it changes |
| --- | --- | --- |
| Project text | The `.velto` file on disk. `Document.source` holds the latest text the engine could read. | An API save or a stable external save updates the document. |
| Parsed arrangement | `Document.project` holds the last valid `Project`. `Document.error` reports a problem with the current file. | Successful parsing replaces the arrangement. A first load that fails leaves `project` null. |
| Shared session | `Status` includes playback, loop bounds, metronome, master gain, meters, export progress, selection, and history availability. `Session` owns the undo and redo stacks. | Transport and selection can change without advancing the revision. Restarting the engine resets this state. |
| Local preferences | [SettingsStore](../../engine/src/settings.rs) manages the UI language, desktop preferences, and recent paths in `settings.json`. | Windows using the same settings file receive changes independently of project history. |
| Window state | `Studio` holds the active tab, command arguments, and a `Draft` with its base revision. | Editing the draft affects only that window until a save succeeds. |

## Follow a mute click from the UI to disk

1. In [the arrangement](../../ui/src/arrangement.rs), clicking **M** on an unmuted `keys` track produces `set_parameter` with the address `track:keys:mute`, `value: true`, and the displayed `revision`. The visible track still reflects the latest engine snapshot.
2. [Remote](../../ui/src/remote.rs) sends JSON through the [protocol client](../../protocol/src/lib.rs). The [connection handler](../../engine/src/main.rs) decodes `Command` and queues a `Call`. The control loop polls file changes between requests.
3. [Session::execute](../../engine/src/session.rs) checks the revision and document error. The [parameter editor](../../engine/src/edit/parameters.rs) resolves the address and checks the value against the [shared definition](../../protocol/src/parameters.rs). [edit::property](../../engine/src/edit.rs) replaces the value in a copy of the text or inserts the missing property just below the track header. Other lines and comments stay in place.
4. `Session::save` strips a leading UTF-8 BOM and parses the entire candidate. For changed text it writes and syncs a temporary file in the same directory. In either case the engine rereads the original. A read failure or a mismatch with `Document.source` returns `conflict`. An unchanged candidate leaves the file and revision untouched.
5. For changed text, the session replaces the file, informs the watcher, clears redo, records the previous valid source for undo, and advances the revision. With an open stream, `refresh` converts the current playback position to beats using the old project. Then `install` applies the new project, clamps the beat to its length, reconciles the selection, and refreshes the audio plan if the stream is open.
6. The immediate reply contains `revision` and `status`. The next `sync` with an older revision returns the updated document, so the GUI shows the new mute state. Other clients can read the same change with `get`.

Undo and redo take a saved source string through the same validation and write path. A session retains up to 20 previous valid source texts. Any client can undo the most recent edit, including a change made by another client. Repairing invalid text leaves no undo step back to the broken version.

## Editing and switching projects

The [project ID](../../engine/src/identity.rs) in the version line scopes all object IDs. For a file without one, the session supplies the same temporary ID to the parser during reload, staging, save and undo. `persist_project_id` saves it through the normal edit path. Blank projects, template instances and copies receive new IDs before validation and publication.

The same save path handles track, clip, and [note edits](../../engine/src/edit/notes.rs). Note indices address the expanded notes in one clip. Editing a clip that shares a pattern can create a separate pattern to preserve other placements. Editing the shared definition in Source changes every placement that still references it.

[Opening or creating a project](../../engine/src/files.rs) changes the active document for every client on this engine. The engine switches watchers, advances the revision, stops playback, and clears history. `save_copy` leaves the active project in place. Relative paths resolve from the active project's directory. A running WAV or AIFF export keeps the snapshot it started with.

## What an external save changes

The session reads the project immediately at startup. For later changes the [watcher](../../engine/src/reload.rs) reopens the file about every 100 ms and waits for two matching reads, including matching errors. `Session::poll` skips duplicates and rechecks new results against disk. If the result is stale, it resets the watcher so the same text can be detected again. Every accepted external change clears both history stacks and advances the revision, even on error.

A syntax error updates the source and diagnostic while leaving the previous arrangement available for playback. A read failure keeps the previous source as well and blocks revision-checked writes. The Source tab and piano roll can therefore describe different versions until the file is repaired. See [recovery steps](CONCERNS.md).

## From patterns to audio frames

The [parser](../../engine/src/format.rs) reads pattern definitions and track placements separately, then resolves references. Each `Track` holds `Clip` values whose `notes` already include repeats and transposition. `Clip.start` counts beats from the beginning of the project. `Note.start` counts from the beginning of that clip. `line` identifies the placement and `pattern_line` the reusable pattern definition.

```text
project_beat = clip.start + note.start
frame = round(project.seconds_at(project_beat) * sample_rate)
```

The [time map](../../protocol/src/time_map.rs) resolves meter changes before placing clips. It counts beats in the current denominator and stores the cumulative quarter notes at each meter change. Tempo points store cumulative seconds. A linear ramp integrates 60 divided by BPM over quarter notes. The inverse maps a device frame back to the playhead beat. The control thread prepares note and metronome frames, including downbeats, before publishing a plan. Loop boundaries and WAV ranges use the same absolute rounding.

In [Glass Tide](../../examples/Sketch.velto), `Coda` starts at bar 15 in 4/4, so `clip.start` is 56. Its first note starts at offset 0. At 108 BPM, that onset is about 31.11 seconds into the song. The piano roll subtracts the clip start to draw its local playhead. Seeking inside the clip adds it back.

## From media references to channel inputs

Only [prepare_media](../../engine/src/session/media.rs) can load file contents. The [access checks](../../engine/src/media/access.rs) confine the read to a directory approved at startup, check the opened file and verify its fingerprint. All placements of a source share immutable decoded frames. The session discards its reference when the source changes. Each export retains only the sources its route and range require, keyed by job ID because the loaded contents can change without a project edit.

The [media plan](../../engine/src/audio/media.rs) intersects half-open clip intervals with the scheduled range. Clip queries, preview and export share the same check for unavailable pitch, stretch and Warp processing. A track insert grants no clip processing capability. The [processor](../../engine/src/audio/media/process.rs) uses the region’s absolute source map for cuts and reverse, converts frame centers between sample rates, and applies local envelopes and shared curves before publication. The control thread or export worker sums overlaps into disjoint spans. The device reads these by absolute frame alongside the instrument, before live input, source delay and inserts.

## How routing determines the audio graph

The `output` property connects a track to another track or to `@master`, the default. If two tracks feed a group, the group sums both inputs with its own instrument before applying its gain and pan. Moving that group above its inputs in the arrangement leaves the sound unchanged.

1. [Project::routing](../../protocol/src/routing.rs) resolves outputs, sends and sidechain inlets, rejects missing targets and cycles, and sorts channels by dependency. Stable track IDs break ties. Soloing a group includes its inputs. Soloing one input keeps the downstream buses open while excluding unrelated sources. A sidechain producer can run with its direct output closed.
2. On the control thread, [Graph::compile](../../engine/src/audio/graph.rs) prepares instrument voices, gain and pan coefficients, independent stereo buffers, delay lines and a serial schedule. Each sum waits for the latest arriving branch. Each insert aligns its main and sidechain inputs before adding its reserved latency once. The plan primes the graph ahead of the output cursor. Up to 64 simultaneous notes share the project voice pool, with onset frame and track ID resolving contention.
3. [Playback::render](../../engine/src/audio.rs) processes up to 128 frames at a time and splits a block at the exact loop or project boundary. The scheduler runs instruments, then channels in dependency order, then the master. It measures each channel after its fader and the master after master gain. The meters in `status.track_peaks` follow display order.
4. At each block boundary the device callback reads the latest plan from a triple buffer. The control thread reclaims retired plans. A 4 ms transition smooths changes from a nonzero output. Each plan has a separate preallocated triple buffer for position, playback state and meters, so an old report cannot overwrite a newer seek.
5. [Live input](../../engine/src/audio/live.rs) uses a separate pool of 64 voices and a bounded single-producer, single-consumer queue. Each accepted press reserves a release slot. The callback resolves the original track ID against the current graph and mixes live voices before channel processing. While stopped it skips arrangement notes and the metronome and keeps the playhead fixed. Only the device receives live events.

The [export queue](../../engine/src/exports.rs) keeps one frozen source per revision. The [worker](../../engine/src/audio/wav.rs) rebuilds the mix or isolates the selected branch using the original mute and solo mask. Each job runs the same graph and scheduler over its absolute frame interval without the preview click or loop. The [file writer](../../engine/src/audio/export_format.rs) packs these frames using the job's format and bit depth. After syncing the temporary file, the worker checks an atomic flag to prevent publication after cancellation. It never replaces an existing destination. The session polls the worker even with no clients connected, updates `status.exports` and emits an `export` event when each job ends.

## Where to verify these behaviors

- [Session logic](../../engine/src/session.rs) shows the write order and the handling of external changes. [Draft handling](../../ui/src/editor.rs) explains how unsaved text survives a new snapshot.
- [Audio tests](../../engine/src/audio.rs) exercise seeking into a sustained note, looping, and the voice limit. [Graph tests](../../engine/src/audio/graph_tests.rs) cover branch summation, cycle rejection, track reordering, plan swaps, and sample agreement between the device callback and WAV output.
