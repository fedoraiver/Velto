# How the engine runs a project

English | [中文](ARCHITECTURE.zh.md)

[Documentation](../README.md) · [Module map](STRUCTURE.md) · [Client connections](INTEGRATIONS.md)

One engine process owns one open project. Connection threads can receive requests concurrently. The engine's control loop executes them against a single `Session`, so all clients observe the same edit order. Separate threads watch the project and settings files. The audio callback runs independently when a stream is open.

## Which state belongs where?

| State | Owner and contents | When it changes |
| --- | --- | --- |
| Project text | The `.velto` file on disk. `Document.source` holds the latest text the engine could read. | An API save or a stable external save updates the document. |
| Parsed arrangement | `Document.project` holds the last valid `Project`. `Document.error` reports a problem with the current file. | Successful parsing replaces the arrangement. A first load that fails leaves `project` null. |
| Shared session | `Status` contains playback, selection, audio errors, and history availability. `Session` keeps the actual undo and redo stacks. | Playback and selection can change without advancing the document revision. Restarting the engine resets this state. |
| Local preference | `SettingsStore` manages `settings.json`. | A language change affects windows using the same settings file. It leaves project history alone. |
| Window state | `Studio` holds the active tab, command arguments, and a `Draft` with its base revision. | Editing the draft affects only that window until a save succeeds. |

## Follow a mute click from the UI to disk

1. In [the arrangement](../../ui/src/arrangement.rs), clicking **M** on an unmuted `keys` track produces `set_track` with the track ID, `mute: true`, and the displayed `revision`. The visible track still reflects the latest engine snapshot.
2. [Remote](../../ui/src/remote.rs) sends JSON through the [protocol client](../../protocol/src/lib.rs). The [connection handler](../../engine/src/main.rs) extracts the optional `lang`, decodes `Command`, and queues a `Call`. The control loop polls file changes between requests.
3. [Session::execute](../../engine/src/session.rs) checks the revision, document error, track ID, and supplied properties. [edit::property](../../engine/src/edit.rs) replaces the value in a copy of the text or inserts the missing property just below the track header. Other lines and comments stay in place.
4. `Session::save` strips a leading UTF-8 BOM, parses the entire candidate, writes and syncs a temporary file in the same directory, then rereads the original. A read failure or a mismatch with `Document.source` returns `conflict`. An unchanged candidate passes through the same checks and, on success, leaves the file and revision untouched.
5. For changed text, the session replaces the file, informs the watcher, clears redo, records the previous valid source for undo, and advances the revision. With an open stream, `refresh` converts the current playback position to beats using the old project. Then `install` applies the new project, clamps the beat to its length, reconciles the selection, and refreshes the audio plan if the stream is open.
6. The immediate reply contains `revision` and `status`. The next `sync` with an older revision returns the updated document, so the GUI shows the new mute state. Other clients can read the same change with `get`.

Undo and redo take a saved source string through the same validation and write path. A session retains up to 20 previous valid source texts. Any client can undo the most recent edit, including a change made by another client. Repairing invalid text leaves no undo step back to the broken version.

## What an external save changes

The session reads the project immediately at startup. For later changes the [watcher](../../engine/src/reload.rs) reopens the file about every 100 ms and waits for two matching reads, including matching errors. `Session::poll` skips duplicates and rechecks new results against disk. If the result is stale, it resets the watcher so the same text can be detected again. Every accepted external change clears both history stacks and advances the revision, even on error.

A syntax error updates the source and diagnostic while leaving the previous arrangement available for playback. A read failure keeps the previous source as well and blocks revision-checked writes. The Source tab and piano roll can therefore describe different versions until the file is repaired. See [recovery steps](CONCERNS.md).

## From patterns to audio frames

The [parser](../../engine/src/format.rs) reads pattern definitions and track placements separately, then resolves references. Each `Track` holds `Clip` values whose `notes` already include repeats and transposition. `Clip.start` counts beats from the beginning of the project. `Note.start` counts from the beginning of that clip. `line` identifies the placement and `pattern_line` the reusable pattern definition.

```text
project_beat = clip.start + note.start
seconds_per_beat = 60 / tempo * 4 / meter_denominator
frame = round(project_beat * seconds_per_beat * sample_rate)
```

In [Glass Tide](../../examples/Sketch.velto), `Coda` starts at bar 15 in 4/4, so `clip.start` is 56. Its first note starts at offset 0. At 108 BPM, that onset is about 31.11 seconds into the song. The piano roll subtracts the clip start to draw its local playhead. Seeking inside the clip adds it back.

- **Control thread.** `Session::send_audio` selects audible tracks, converts notes to timed tones, and supplies gain, pan, and sound. [Playback::prepare](../../engine/src/audio.rs) sorts events, assigns up to 64 simultaneous voices, and finds the first relevant note for each voice at the requested position.
- **Device callback.** A single slot holds the newest pending plan. At the start of each buffer the callback uses `try_lock` to swap it in, leaving the old plan in the slot for disposal off the audio thread. The callback keeps the current plan if the slot is busy and smooths transitions over 4 ms. `Playback::step` mixes a frame and advances or loops the playhead. The callback reports position and playback state only if it can lock the slot and no newer plan is pending. The session converts the reported seconds to beats.

## Where to verify these behaviors

- [Session logic](../../engine/src/session.rs) shows the write order and the handling of external changes. [Draft handling](../../ui/src/editor.rs) explains how unsaved text survives a new snapshot.
- [Audio tests](../../engine/src/audio.rs) exercise plan replacement, seeking into a sustained note, looping, and the voice limit.
