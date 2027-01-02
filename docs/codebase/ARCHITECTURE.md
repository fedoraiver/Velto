# How the engine runs a project

English | [中文](ARCHITECTURE.zh.md)

[Documentation](../README.md) · [Module map](STRUCTURE.md) · [Client connections](INTEGRATIONS.md)

The [Manager](../../manager/src/manager.rs) runs as a separate process, `velto-manager.exe`. It keeps the local session directory and reuses a session that matches the selected `.veltopack`. For a new session it starts `velto-engine.exe` from the same build with `--managed`. Clients that specify `--port` connect directly to the engine. In both modes the engine verifies the package and manages the [working files](../../engine/src/package_workspace.rs). Bare `.velto` files and directories cannot serve as project entry points.

One `velto-engine` process owns one open project. [Connection threads](../../engine/src/main.rs) decode WebSocket requests and send them through a bounded queue. One control thread polls file watchers, devices and jobs and dispatches requests to a single `Session`. Clients in the same workspace see the same edit order. The audio callback consumes prepared plans independently.

Direct clients share one working copy. In [managed sessions](../collaboration.md), each connection can request `"shared"` or `"independent"` at `bind_session`. Owners and Editors with direct editing rights default to the shared workspace. Contributors, Reviewers and Viewers stay isolated. The same Actor can use different workspaces on different authorized connections.

The [desktop](../../ui/src/main.rs) runs in a separate process. A network worker polls `sync` while egui draws built-in and [custom panels](../../ui/src/custom_panels/editor.rs) from the latest snapshot. Detached panels share the same studio and connection. Users can dock, hide or pin panels and save layouts. Restoring a layout grants no script or device permissions.

The [command catalog](../../engine/src/api.rs) comes from the typed `Command` enum. The desktop Actions panel and MCP use `describe` to discover operations. Mixer and custom panel controls send the same project commands as other clients. See [client connections](INTEGRATIONS.md) for the CLI, MCP, Node.js and trusted Python actions.

## Which state belongs where?

| State | Owner and contents | When it changes |
| --- | --- | --- |
| Project package | `package.path` identifies the outer `.veltopack`. In a managed session, `shared_snapshot` reads the saved document. | [Saving](../../engine/src/session/managed.rs) checks the working files and original package. Saving preserves workspace undo and redo. A direct save leaves the revision unchanged. A managed save with changes advances the saved revision. |
| [Workspace](../../engine/src/session/drafts.rs) | The engine tracks the working document, revision and undo and redo stacks for each workspace. | An edit changes the workspace. `package.dirty` indicates pending changes. `sync_workspace` can merge a newer save into a managed draft. |
| Project text | The working copy holds `project.velto`. `Document.source` holds the latest text the engine could read. | Applying an edit or accepting a stable external change to the working text updates the document. |
| [Resource pool](../../engine/src/resource_pool.rs) | `.velto-resources` holds retained versions and protection flags. Media entries describe embedded or linked sources by path and bounds. | Removing a placement or expiring undo history leaves retained resources available. Changing protection advances `revision` without changing the text or undo stacks. |
| Parsed arrangement | `Document.project` holds the last valid `Project`. `Document.error` reports a problem with the current file. | Successful parsing replaces the arrangement. A first load that fails leaves `project` null. |
| Session and connection | `Status` includes playback, loop bounds, metronome, master gain, meters, export progress, selection and the current workspace's history availability. | Transport and selection can change without advancing the revision. Direct clients share a selection. Each managed connection has its own selection and can follow another connection. The playhead and selection reset on restart. |
| Local preferences | [SettingsStore](../../engine/src/settings.rs) manages the UI language, workspace, device choices, backup policy and recent paths in `settings.json`. | Windows using the same settings file receive changes independently of project history. |
| Window state | `Studio` holds the active tab, command arguments and a Source `Draft` with its base revision. | Unapplied Source edits stay in the window. Applying them updates the workspace. |

## Follow a mute click from the UI to disk

1. In [the arrangement](../../ui/src/arrangement/headers.rs), clicking **M** on an unmuted `keys` track produces `set_parameter` with the address `track:keys:mute`, `value: true`, and the displayed `revision`. The visible track still reflects the latest engine snapshot.
2. [Remote](../../ui/src/remote.rs) sends JSON through the [protocol client](../../protocol/src/lib.rs). The [connection handler](../../engine/src/main.rs) decodes `Command` and queues a `Call`. The control loop polls file changes between requests.
3. [Session::execute_from](../../engine/src/session.rs) checks the revision and document error. The [parameter editor](../../engine/src/edit/parameters.rs) resolves the address and checks the value against the [shared definition](../../protocol/src/parameters.rs). [edit::property](../../engine/src/edit.rs) replaces the value in a copy of the text or inserts the missing property just below the track header. Other lines and comments stay in place.
4. `Session::save` removes a leading UTF-8 BOM and parses the candidate. If unchanged, it verifies the original and returns without advancing the revision. If the text changed, the session writes and syncs a temporary file beside the internal `project.velto`. It checks the original, [preserves resource versions](../../engine/src/session/resources.rs) and checks the original again just before replacing it. A read failure or text mismatch returns `conflict`.
5. For changed text, the session replaces the file, informs the watcher, clears redo, records the previous valid source for undo, and advances the revision. With an open stream, `refresh` converts the current playback position to beats using the old project. Then `install` applies the new project, clamps the beat to its length, reconciles the selection, and refreshes the audio plan if the stream is open.
6. The immediate reply contains `revision` and `status`. The next `sync` with an older revision returns the updated document, so the GUI shows the new mute state. Other clients in that workspace can read the same change with `get`. The outer package still holds the last save.

## Workspace history and saved versions

Undo and redo follow workspace order across Actors. A managed client other than the verified desktop must send the workspace `revision` and the matching `status.undo_id` or `status.redo_id` as `transaction_id`. For managed undo and redo the engine checks `edit`, `undo` and current scope. Repairing invalid text leaves no undo step back to the broken version. [History settings](../studio.md) control retention.

For selective undo, check `list_changes` for dependencies and eligibility before using `undo_change`. To reverse an earlier workspace transaction or saved Git commit, preview `revert_transaction` or `revert_commit` and resolve conflicts before applying. A [reversal](../../engine/src/session/changes/revert.rs) that changes content adds a draft transaction. It leaves saved commits intact.

Managed `save_package` requires `edit` and `save` and covers the whole workspace. Owners have `save` by default. Editors need it explicitly. Contributors submit [proposals](../../engine/src/session/draft_proposals.rs). Accepting a draft proposal publishes only the changes in the reviewed version. Later edits and the reviewer's pending changes stay out of the project.

The [Git history](../../engine/src/session/version_git.rs) stages a candidate commit before package replacement and advances the branch after the write succeeds. If the branch update fails, the candidate remains available for recovery. Check the saved package before retrying. The [write-ahead log and periodic snapshots](../../engine/src/session/draft_store/journal.rs) protect unsaved drafts independently of undo retention. Recovering a draft creates no Git commit.

## Editing and opening another package

The [project ID](../../engine/src/identity.rs) in the version line scopes all object IDs. For a file without one, the session supplies the same temporary ID to the parser during reload, staging, save and undo. `persist_project_id` saves it through the normal edit path. Blank projects, template instances and copies receive new IDs before validation and publication.

A source can have many instances. A clip UID identifies one placement across track moves. A [note edit](../../engine/src/edit/notes.rs) can give a placement its own pattern. Editing a shared definition affects all placements that still use it.

Opening another package with `open_session` leaves existing clients on their original session. For a blank project, supply an unused absolute `.veltopack` path, `desktop` and `create: true`. For an independent copy, use `pack_project`. A [directory export](../../engine/src/session/collect.rs) with `collect_project` is an archive only. See [storage and recovery](INTEGRATIONS.md) for templates and backups.

An ordinary [transaction](../../engine/src/transaction.rs) stages edits in order against one revision. `preview_transaction` returns a preview. `transaction` accepts an optional `name`, validates the batch again and records a changed result as one workspace undo step. [Resource cleanup](../../engine/src/session/resources/purge.rs) has a separate preview. Purging is permanent and requires explicit confirmation to discard affected history states.

## Media edits and processing limits

Today each [media placement](../../engine/src/edit/regions.rs) keeps its source range, gain, fades, pitch, stretch and [Warp time map](../../protocol/src/media/warp.rs). The project and undo history preserve these edits. The engine can save recorded takes as WAV files. Only explicitly prepared files can supply media clips for playback and export.

The [native media processor](../media-stretch.md) follows the absolute source map across seeks and page boundaries. Pitch can vary independently of duration. ARA uses the bound source and preserves its mapping restrictions, including during bypass. A missing required endpoint blocks the operation.

## What an external save changes

The session reads the internal `project.velto` at startup. The watcher tracks that working text. Replacing the outer package separately can cause a conflict on writeback. For later changes the [watcher](../../engine/src/reload.rs) reopens the file about every 100 ms and waits for two matching reads, including matching errors. `Session::poll` skips duplicates and rechecks new results against disk. If the result is stale, `Session::poll` resets the watcher so it can detect the same text again. Every accepted external change clears both history stacks and advances the revision, even on error.

A syntax error updates the source and diagnostic while leaving the previous arrangement available for playback. A read failure keeps the previous source as well and blocks revision-checked writes. The Source tab and piano roll can therefore describe different versions until the file is repaired. See [recovery steps](CONCERNS.md).

## From patterns to audio frames

The [parser](../../engine/src/format.rs) reads pattern definitions and track placements separately, then resolves references. For a pattern placement, `Clip.notes` already includes repeats and transposition. `Clip.start` counts beats from the beginning of the project. `Note.start` counts from the beginning of that clip. `line` identifies the placement and `pattern_line` the reusable pattern definition.

```text
project_beat = clip.start + note.start
frame = round(project.seconds_at(project_beat) * sample_rate)
```

The [time map](../../protocol/src/time_map.rs) resolves meter changes before placing clips. It counts beats in the current denominator and stores the cumulative quarter notes at each meter change. Tempo points store cumulative seconds. A linear ramp integrates 60 divided by BPM over quarter notes. The inverse maps a device frame back to the playhead beat. The control thread prepares note and metronome frames, including downbeats, before publishing a plan. Loop boundaries and WAV ranges use the same absolute rounding.

In [Glass Tide](../../assets/templates/Sketch.veltopack), `Coda` starts at bar 15 in 4/4, so `clip.start` is 56. Its first note starts at offset 0. At 108 BPM, that onset is about 31.11 seconds into the song. The piano roll subtracts the clip start to draw its local playhead. Seeking inside the clip adds it back.

## From media references to channel inputs

[prepare_media](../../engine/src/session/media.rs) loads files for playback. [collect_project](../../engine/src/session/collect.rs) can archive original bytes without decoding them. The [access checks](../../engine/src/media/access.rs) verify the opened file and fingerprint. External originals require approved access. Managing generated media owned by the package requires no CLI directory grant. All placements of a prepared source share its immutable snapshot. The engine keeps decoded frames in memory or verifies each 64 KiB page it reads from an anonymous file. Each [reader](../../engine/src/audio/media/storage.rs) has its own cursor and can cache two adjacent blocks of up to 8,192 decoded frames each. The session discards its reference when the source definition changes. Each export retains only the sources its route and range require, keyed by job ID because the loaded contents can change without a project edit.

The [media plan](../../engine/src/audio/media.rs) intersects half-open clip intervals with the scheduled range. Muted placements keep their references but do not enter the preparation plan. Clip queries, preview and export share the same check for unavailable pitch, stretch and Warp processing. A track insert grants no clip processing capability. The [processor](../../engine/src/audio/media/process.rs) uses the region's absolute source map for cuts and reverse playback. It converts frame centers between sample rates and applies local envelopes and shared curves as it prepares each span. The control thread or export worker sums overlaps into disjoint spans for short plans.

For [long plans](../../engine/src/audio/media/stream.rs), a producer prepares up to four pages of mixed frames, each at most 8 MiB across all participating tracks. A seek that still requires streaming gets a separate window. The graph owner checks page availability before each fragment and retires pages after deciding which helper results to use. Helpers never move the cursor. The device reads by absolute frame alongside the instrument, before live input, source delay and inserts. When switching plans, it signals the old producer to stop. Joining the thread stays outside the callback.

## Curves and MIDI

A curve source holds points. Each instance maps the shape onto a target and beat range. A note binding follows the note's ID, start and length. [Lane preparation](../../protocol/src/curves/links.rs) resolves a shared time or value axis before applying the instance's [transform chain](../curve-links.md). The [audio plan](../../engine/src/audio/controls/mod.rs) and [MIDI file exporter](../../engine/src/midi/export.rs) use this same preparation. Both sample velocity at note onset. MIDI 1.0 export keeps note-specific expression out of channel-wide control messages.

[Recording MIDI](../midi-recording.md) converts timed messages into notes and control curves in one transaction. [Live ports](../midi-ports.md) have their own routes. Playing an arrangement sends no messages to physical MIDI outputs.

[Per-note expression](../note-expression.md) follows the note occurrence. MIDI 1.0 processing reserves plain and fixed channels before assigning expression members at a frame. The event packer checks the whole input before splitting at frame boundaries. Retrospective MIDI records authorized input on the owning direct connection after console filtering and before the track processor chain. Recovery verifies the source, drains pending events and checks the request again. Revocation clears that connection's data.

## How the Audio Graph runs

The `output` property routes a track to another track or to `@master` by default. A group sums its inputs with its own instrument before gain and pan. The graph runs built-in synthesis. Insert slots reserve latency and routing. [Offline plug-in devices](../plugin-history.md) store state without running third-party processors. An isolated [worker](../plugin-host.md) can process VST2, VST3 and CLAP inserts through bounded shared memory. On macOS arm64 the worker also processes [Audio Units](../audio-units.md) after a successful scan of the pinned registration. Its private protocol carries the format of each instance. Only groups with VST3 devices need the native SDK bridge.

1. [Project::routing](../../protocol/src/routing.rs) resolves outputs, sends and sidechain inlets, rejects missing targets and cycles, and sorts channels by dependency. Stable track IDs break ties. Soloing a group includes its inputs. Soloing one input keeps the downstream buses open while excluding unrelated sources. A sidechain producer can run with its direct output closed.
2. For playback the control thread calls [Graph::compile](../../engine/src/audio/graph.rs) to prepare voices, fader and MIDI controls, buffers and delay lines. The [scheduler](../../engine/src/audio/graph/schedule.rs) groups required strips by the longest path of enabled inputs, including sends, sidechains and instrument returns. Each destination sums inputs in stable source and edge order regardless of when helpers finish. Delay compensation aligns branches and sidechains. The arrangement shares 64 voices.
3. In the CPAL callback, [Device::write](../../engine/src/audio.rs) passes at most 128 frames to `Playback::mix`, splitting at loop and project boundaries. The source stage prepares built-in voices, media and scheduled MIDI. The callback mixes any ARA output before adding live input. The graph processes strips and hosted inserts by level, followed by the master. During preview, up to three persistent [helpers](../../engine/src/audio/graph/lane.rs) per plan can process replayable sources and strips on channels without inserts. Each helper starts at the front of a private batch. The callback checks for the result before taking each job from the end. It accepts only the remaining prefix and never waits for a helper. The callback retains ownership of live events, delay lines and plug-in exchanges. The [track load report](../../engine/src/audio/graph/metering.rs) excludes ARA packet exchange time and the private audio buffers of the [ARA endpoint](../../engine/src/audio/ara.rs). Meter readings in `status.track_peaks` follow display order.
4. At each block boundary the device callback reads the latest plan from a triple buffer. The control thread reclaims retired plans. A 4 ms transition smooths changes from a nonzero output. Each plan has a separate preallocated triple buffer for position, playback state and meters, so an old report cannot overwrite a newer seek.
5. [Live input](../../engine/src/audio/live.rs) uses a separate pool of 64 voices and a bounded queue with reserved releases. [Audio capture](../../engine/src/audio/capture.rs) queues input frames for monitoring or a take. [Writing the take](../../engine/src/session/audio_recording/writer.rs), running scripts and handling network requests all happen outside the callbacks.

The [export queue](../../engine/src/exports.rs) validates the batch format, rate, bit depth, paths and frame counts including the tail before admitting the batch. It saves the project source at submission. The [offline worker](../../engine/src/audio/wav.rs) builds a separate plan for the mix or stem, excluding live input, the preview click and looping. The [realtime writer](../../engine/src/audio/realtime_export/writer.rs) consumes captured frames on a worker thread. Both pass the result of optional [loudness processing](../../engine/src/audio/loudness.rs) to the [encoder](../../engine/src/audio/codecs.rs). Encoding and file I/O stay outside the audio callback.

The encoder finishes buffered packets, patches headers when required and flushes the staged file. Offline progress can reach the frame count after successful encoding. For realtime exports the session rechecks the connection, permissions, source and cancellation before publishing without overwrite. Only then does it report the final count. Clients use `status.exports` and wait for `completed` to confirm publication in either mode.

An export can give a helper exclusive ownership of a whole strip, including its inserts, and wait for it at the join. Each strip stage keeps the insert order intact on one thread. The earlier source stage can run on a different thread. A single available CPU, a narrow stage or an unavailable helper leaves work on the caller. Fragments shorter than 32 frames stay local.

## Plug-in processes, project history and rendered copies

A placed device has a stable instance ID. Its class identifies the plug-in type. A [running group](../../engine/src/plugins/host/mod.rs) also has a generation so that delayed requests cannot control a replacement process. A sidechain or auxiliary output makes that insert a separate group.

[Routing](../../protocol/src/routing.rs) keeps sorted, distinct auxiliary numbers in `input_buses` and `output_buses` for each insert. Bus 0 is implicit. The [graph](../../engine/src/audio/graph.rs) assigns one buffer per connected auxiliary bus in each direction. Multiple sends can share a bus. Mute and solo change which signals pass without changing those assignments.

[Pause and silence](../../engine/src/audio/performance.rs) take effect at a block boundary. Pause keeps the graph alive and freezes the arrangement clock. Sounding notes spend their remaining duration in audio frames. An old status report cannot restart playback before the callback acknowledges the pause. If resuming requires a new graph, priming skips notes that started before the pause. An explicit seek still reconstructs notes at the new position.

Each cut records how many live input events have been published. A single-track cut also carries the stable track ID. The callback clears the affected delays and voices and smooths the output transition over about 2 ms. IPC 23 uses a separate reset sequence to discard stale replies. VST2 and VST3 coordinate the processing and owner threads. CLAP resets on the processing thread.

[IPC 23](../../engine/src/plugins/host/ipc.rs) carries the ordered selections. The engine and worker derive the [shared memory layout](../../engine/src/plugins/host/shared/ring.rs) from the two list lengths. The engine creates the mapping and writes both ring strides. The worker checks the IPC version and total byte count before opening the mapping, then verifies both strides. Native buffers still cover the declared layout. [VST3 ABI 9](../../engine/src/plugins/host/native/bridge.h) passes the two lists at creation and reuses compact slots for the reply after reading all inputs. VST2 reports exact channel counts so a change within one pair cannot pass the layout check.

IPC 23 and `velto_vst3_abi_9` identify the note layout before use. Each note occupies 24 bytes and a block occupies 12072 bytes. A matching size alone cannot establish compatibility. VST3 reserves 1152 event slots for resets and a full packet. The ABI export does not enable the macOS VST3 editor. Windows rechecks the module and approval before reusing a warm worker. On macOS the child inherits the mapping and any approved read-only ARA descriptor.

During live processing, the engine sums the plug-ins' native delays and adds the [pipeline delay](../../engine/src/plugins/host/shared.rs) once per group. The sample rate determines that delay. Offline processing adds no pipeline delay. After a fault the graph preserves the group's total latency, passes dry audio through effects and silences instruments and auxiliary outputs. Restart requires matching device identities and a checkpoint. The verified, engine-launched desktop can restart a group directly. Other local clients still require approval.

A verified native parameter gesture can update both the component and controller state. The engine commits the state references to the same [history](../../engine/src/session/plugin_history.rs) as clip and mixer edits. The desktop supplies effective undo and redo bindings to approved editor frames. Loading the project grants no authority to start a worker or control its windows. Check [native gesture support](../plugin-history.md) before relying on undo for edits that a plug-in makes internally.

[Offline processing](../../engine/src/plugins/host/offline.rs) follows the buses required by each output and verifies module identity and saved state. [Freeze](../hosted-freeze.md) requests fresh approval for active chains. It captures the signal after the inserts and before the fader, preserving floating-point headroom. Only active placements supply the render. `frozen_clip` and `frozen_media_clip` retain the original UIDs. Reference checks also include inactive [track versions](../track-versions.md). Thaw can restore the originals even when the generated file is missing.

[Modulation](../modulation-vca.md) adds detector dependencies to scheduling and isolation. A late detector can delay the target's post-fader path. [Physical outputs](../physical-routing.md) read that path once. [Metering](../level-meters.md) collects retired reports by project, track ID and reset generation, before ordinary output limiting. The [realtime export](../realtime-export.md) worker finishes encoding and synchronizes a temporary file. The session rechecks the source, the original connection, grants and cancellation before publishing without replacement. Only `completed` confirms publication.

## Where to verify these behaviors

- [Session logic](../../engine/src/session.rs) shows the write order and the handling of external changes. [Draft handling](../../ui/src/editor.rs) explains how unsaved text survives a new snapshot.
- [Graph tests](../../engine/src/audio/graph_tests.rs) and [control tests](../../engine/src/audio/controls/tests.rs) describe expected behavior in memory. Real device, driver and latency checks require separate verification.
