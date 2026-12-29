# Limits and troubleshooting

English | [中文](CONCERNS.zh.md)

[Documentation](../README.md) · [Architecture](ARCHITECTURE.md) · [Testing](TESTING.md)

## Protect unsaved work first

| Symptom | Likely cause | What to do |
| --- | --- | --- |
| **Save project** is disabled for a modified draft | The [draft](../../ui/src/editor.rs) is based on an older revision. Even a mute click can advance the project revision. | Copy your edits somewhere safe. Discard and reload the draft, merge the changes into the latest text, then validate and save. |
| A command returns `conflict` | [Session](../../engine/src/session.rs) found a stale revision, a read failure, or different disk content before replacement. | Check the file. The watcher needs two matching reads to report an external save. Wait for `source` to show the expected text, then merge only your changes using its revision. Reusing old text with a new revision can overwrite other work. |
| `source` reports a read error | The engine kept the last readable text, or an empty string on first load. Writes fail even with the current revision. | Restore a readable UTF-8 file of at most 4 MiB at the path in `get` → `result.document.file`. Wait for the read error to clear, then fetch `source` and `revision` together. |
| The arrangement still shows the old notes | An external save failed to parse. The engine kept the previous valid project. Without one, the arrangement stays empty. | Check `document.error` and repair the indicated line in Source or the external editor. A valid `apply` or `replace` can repair the text. `set_tempo` and `set_track` require valid source. |
| Undo became unavailable | An external update, project switch, or engine restart cleared the shared history. | Recover from the external editor's history or a saved copy. The engine keeps its undo history in memory. |

The final disk check and file replacement are separate operations. An external save can still land between them. When several people or agents edit at once, send changes through the same engine and merge on conflict.

## Find the source of silence

1. Check `status.playing`, `status.beat`, and the loop bounds. A clip only sounds during its notes. When looping is enabled, playback wraps at `loop_end` and resumes at `loop_start`. An end of 0 follows the project end. If playback starts outside a custom loop, the playhead moves to its start. Set both bounds to 0 to restore whole-project looping.
2. Follow the [output path](../../protocol/src/lib.rs) from the source track through its buses. Check mute, solo, gain, and pan at each stage, then check `status.master_gain`. A muted bus silences all its inputs. A soloed bus includes its inputs. A soloed source passes through the downstream buses. Compare `status.track_peaks` in track order with the stereo master readings in `status.peaks` during playback.
3. Inspect `status.audio_error`. The [device backend](../../engine/src/audio.rs) opens the default output on demand. Restore the device and call `play` again. If only some notes drop out, count overlapping notes across all audible tracks. When all 64 voices are occupied, the engine skips additional notes starting then.

## Diagnose routing and file operations

- **Invalid route.** Set `output` to an existing track ID or `@master`. A track cannot feed itself, even indirectly. Before deleting a destination, reroute its inputs. If an external edit creates a cycle, the previous valid arrangement remains playable until you fix the indicated line.
- **Missing audio file.** Open **File → Export audio** or check the job's `state`, `path` and `error` in `status.exports`. The [queue](../../engine/src/exports.rs) processes one file at a time. Keep the engine running until completion. Retry with an unused name in a writable directory. Check the [format's extension and size limit](../export-formats.md). The metronome and loop are for preview only.
- **MIDI differs from playback.** [MIDI export](../../engine/src/midi.rs) writes notes from all tracks, including muted tracks. Use WAV to capture the mix. Import replaces the active arrangement and supports metrical format 0 or 1 files up to 4 MiB with fixed tempo and meter. Save a copy before importing or use undo to restore the earlier text.

## Connections and local settings

- **Waiting for engine or reconnecting.** From the repository root in PowerShell, run `.\target\debug\velto.exe --port 47351 status` with the actual port. Check `get` for the project path. After a disconnect, [the GUI worker](../../ui/src/remote.rs) discards queued commands. A command already sent may have succeeded. Check the state before resubmitting.
- **MCP connects but tools fail.** The bridge can answer initialization locally. Check `tools/list` to exercise the engine connection. Only trusted local programs should have access to this [write-capable endpoint](INTEGRATIONS.md).
- **Language does not change.** Check `settings_file` and `settings_error` in `get_settings`. If the [settings file](../../engine/src/settings.rs) is invalid, repair it externally with `language` set to `"en"` or `"zh"`. Wait for the error to clear before retrying `set_settings`. The language setting affects the interface. Engine diagnostics and API descriptions stay in English.

## Boundaries to check before extending the prototype

| Area | Current implementation | What to check when changing it |
| --- | --- | --- |
| Project size | [Parsing](../../engine/src/format.rs) limits a project to 4 MiB, 1,024 tracks, and 20,000 clips. Source and expanded notes each have a limit of 100,000. Repetition can exhaust the second limit first. | Test both short patterns with many placements and a single large pattern. Check memory and processing time before raising limits. |
| File monitoring | The [watcher](../../engine/src/reload.rs) repeatedly reads the full file to detect edits even when size and timestamp match. | Measure disk and CPU cost with multiple projects. Retain same-size edit and replacement tests when changing polling. |
| Playback changes | The control thread rebuilds the [audio graph](../../engine/src/audio/graph.rs) and its dependency levels. The device switches plans at block boundaries. | Measure repeated seeks, long bus chains and short loops on dense projects. Check triple-buffer publication while the device still uses the previous plan. Delay a helper and verify that the callback can finish without allocation or waiting. Check stable summation at joins and rejection of late results. |

The current [operation catalog](../../engine/src/api.rs) supports one output per track, built-in synthesis, and file exchange. Recording and [VST3 hosting](../plugin-host.md) require explicit permission. Sends participate in dependency checks. The engine rejects routing cycles.
