# Limits and troubleshooting

English | [中文](CONCERNS.zh.md)

[Documentation](../README.md) · [Architecture](ARCHITECTURE.md) · [Testing](TESTING.md)

## Protect unsaved work first

| Symptom | Likely cause | What to do |
| --- | --- | --- |
| **Save project** is disabled while Source shows an asterisk | The [draft](../../ui/src/editor.rs) is based on an older revision. Even a mute click can advance the project revision. | Copy your edits somewhere safe. Discard and reload the draft, merge the changes into the latest text, then validate and save. |
| A command returns `conflict` | [Session](../../engine/src/session.rs) found a stale revision, a read failure, or different disk content before replacement. | Check the file. The watcher needs two matching reads to report an external save. Wait for `source` to show the expected text, then merge only your changes using its revision. Reusing old text with a new revision can overwrite other work. |
| `source` reports a read error | The engine kept the last readable text, or an empty string on first load. Writes fail even with the current revision. | Restore a readable UTF-8 file of at most 4 MiB at the path in `get` → `result.document.file`. Wait for the read error to clear, then fetch `source` and `revision` together. |
| The arrangement still shows the old notes | An external save failed to parse. The engine kept the previous valid project. Without one, the arrangement stays empty. | Check `document.error` and repair the indicated line in Source or the external editor. A valid `apply` or `replace` can repair the text. `set_tempo` and `set_track` require valid source. |
| Undo became unavailable | An external update cleared the shared history, or the engine restarted. | Recover from the external editor's history or a saved copy. The engine keeps its undo history in memory. |

The final disk check and file replacement are separate operations. An external save can still land between them. When several people or agents edit at once, send changes through the same engine and merge on conflict.

## Find the source of silence

1. Check `status.playing` and `status.beat`. When playback reaches the project end, it wraps to the start if looping is enabled and stops otherwise. Seeking directly to the end (`frame == length`) can stop playback even with looping enabled. At the end, call `play` to restart from the beginning. The engine checks the audio frame because rounding can leave the reported beat slightly below the project length. A clip only sounds during its notes.
2. Inspect the track's mute, solo, and gain values. [Project::audible](../../protocol/src/lib.rs) always excludes muted tracks. If any track has solo enabled, all tracks without solo are excluded too. A single muted solo track can therefore silence the entire project.
3. Inspect `status.audio_error`. The [device backend](../../engine/src/audio.rs) opens the default output on demand. Restore the device and call `play` again. If only some notes drop out, count overlapping notes across all audible tracks. When all 64 voices are occupied, the engine skips additional notes starting then.

## Connections and local settings

- **Waiting for engine or reconnecting.** From the repository root in PowerShell, run `.\target\debug\velto.exe --port 47351 status` with the actual port. Check `get` for the project path. After a disconnect, [the GUI worker](../../ui/src/remote.rs) discards queued commands. A command already sent may have succeeded. Check the state before resubmitting.
- **MCP connects but tools fail.** The bridge can answer initialization locally. Check `tools/list` to exercise the engine connection. Only trusted local programs should have access to this [write-capable endpoint](INTEGRATIONS.md).
- **Language does not change.** Check `settings_file` and `settings_error` in `get_settings`. If the file is invalid, repair it externally with `language` set to `"en"` or `"zh"`. Wait for the error to clear before retrying `set_settings`. A one-request `lang` override does not change the [saved preference](../../engine/src/settings.rs).

## Boundaries to check before extending the prototype

| Area | Current implementation | What to check when changing it |
| --- | --- | --- |
| Project size | [Parsing](../../engine/src/format.rs) limits files to 4 MiB and checks source notes and expanded notes separately against 100,000. Repetition can exhaust the second limit first. | Test both short patterns with many placements and a single large pattern. Check memory and processing time before raising limits. |
| File monitoring | The [watcher](../../engine/src/reload.rs) repeatedly reads the full file to detect edits even when size and timestamp match. | Measure disk and CPU cost with multiple projects. Retain same-size edit and replacement tests when changing polling. |
| Playback changes | [The session](../../engine/src/session.rs) rebuilds tones for audible tracks when updating an open audio stream. The callback swaps in the latest prepared plan. | Measure repeated seeks on dense projects. Keep preparation off the callback and test updates while the shared slot is busy. |

The prototype supports built-in synthesizer preview. Recording, plugin hosting, and audio file export remain outside the current [operation catalog](../../engine/src/api.rs).
