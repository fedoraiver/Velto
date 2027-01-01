# Edit expression for one note

English | [中文](note-expression.zh.md)

## Pick an occurrence

1. Select a MIDI clip containing notes. In **Curves**, open **Shared curves**. Choose **+ Target**, then **Note expression (MPE)**.
2. Find the row by MIDI key, onset in project beats and occurrence ID. Two notes can share a pitch and start time. Each repeat also has its own ID.
3. Choose an axis marked **+** to create a private source and a lane that follows the note. Draw the curve in the focused lane. Choosing an existing axis focuses it without editing the project. The lane tooltip shows the target and occurrence ID.

| Axis | Address for track `keys`, channel 1 | Native range | Initial value |
| --- | --- | --- | --- |
| Pitch bend | `midi:keys:1:pitch_bend` | −8192 to 8191 | 0 |
| Note pressure | `midi:keys:1:channel_pressure` | 0 to 127 | 0 |
| Slide (CC 74) | `midi:keys:1:cc:74` | 0 to 127 | 64 |

The address uses the [instrument part](guide.md) channel when assigned, otherwise the track channel, which defaults to 1. If you change the routing, check that the lane still targets the effective channel.

## Edit and inspect the binding

The [menu](../ui/src/curves/bind/mpe.rs) sends one revision-checked `edit_curves` request. It adds a source and an instance with `note_id` in one undo step. The ID is the displayed occurrence's `id`. Several notes can share the pattern's `source_id`. The instance follows the occurrence's start and length. A stale revision or invalid binding rejects the entire edit.

For [script edits](curve-links.md), use `project.write`. Reading the project and sampling require `project.read`. In a managed session, direct edits require `edit` access to the affected tracks. Editing a lane grants no authority to start a plug-in. To inspect a binding, give `sample_curve` its address, project beat and occurrence ID. Replace the ID below with one from the selected clip.

```json
{"op":"sample_curve","address":"midi:keys:1:cc:74","beat":4.25,"note_id":"note-0"}
```

Check both `instance` and `value` in the response. Outside the binding, a global lane at that address can supply the value. With neither lane active, the value is `null`. Omitting `note_id` reads only the global lane.

## What reaches an approved instrument

The [scheduler](../engine/src/audio/graph/hosted.rs) sends the current values on attack or re-entry after a jump. It combines changes to several axes on one frame. A release precedes reuse of the same voice slot. The next attack gets a new ID. During a sustain tail, the first frame after the binding restores neutral values.

- Native CLAP sends tuning in semitones, pressure and brightness. VST3 uses tuning, polyphonic pressure and brightness. Both associate events with the attack ID. A bend of 4096 units means one semitone. Pressure and slide map to values between 0 and 1. Support depends on the instrument.
- VST2 and CLAP MIDI use [MIDI 1.0 member channels](../engine/src/plugins/host/shared/mpe.rs). Configure the receiver for a lower MPE zone with channel 1 as manager and channels 2 through 16 as members. Match its pitch bend range to ±2 semitones for the same pitch response. The host sends raw 14-bit bend, channel pressure and CC 74.
- Plain notes, live notes and fixed parts keep their channels. The host reserves them before assigning members on that frame. It can release the oldest expressive member when all are busy. Before reusing a member it sends Note Off and resets the axes it used. Fixed parts and notes with no available or reclaimable member keep their original note channel and omit isolated expression.

A [worker packet](../engine/src/plugins/host/shared/notes.rs) holds 256 note records. Dense batches split between frames. The affected group fails if a frame exceeds 256 records, a batch exceeds 4096 records or the delay queue has no room for the pending events. In each case, the host sends none of the batch. Check [host status and recovery](plugin-host.md). These lanes do not send to hardware, change raw MIDI recording or add per-note control messages to MIDI file export.
