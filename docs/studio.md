# Studio tour

English | [中文](studio.zh.md)

[Documentation](README.md) · [User guide](guide.md) · [Module map](codebase/STRUCTURE.md)

Open a copy of **Glass Tide** with the [quick start](../README.md). The [example project](../examples/Sketch.velto) has five tracks, 16 bars, and four sections. Saving the source or toggling mute or solo writes directly to the open file.

## Read the window from top to bottom

| Area | What you see | What you can do |
| --- | --- | --- |
| Toolbar | Project title, position, BPM, meter, and connection status when space permits | Play, pause, stop and rewind, loop the whole project, or open Settings. Undo and Redo also appear when there is room. Space toggles playback when Settings is closed and no control needs keyboard input. |
| Arrangement | Section names and a bar ruler above colored clips. Each row is a track. | Click the ruler to seek. Click the track name or empty space in its row to select just the track and clear the clip selection. Click a clip to select both. |
| Track headers | Name, gain in dB, **M** and **S** | **M** toggles mute. **S** toggles solo. With any solo enabled, only unmuted solo tracks sound. Edit gain and pan with `set_track` in Actions or in the source. |
| Lower panel | Piano roll, Source, and Actions tabs. A selected clip shows its ID, note count, and source line. | Switch tabs to inspect notes, edit a draft, or run a command. The line number points to the `clip` placement. |
| Footer | File name, engine endpoint, and `rev`. Warnings take precedence over normal status. | Hover over a truncated warning for details. If several problems occur, the window shows connection, project, settings, then audio errors in priority order. |

## Follow one clip through the tabs

For the exact toolbar position and `beat` value shown below, start a fresh engine and complete these steps before any client calls `play`. Once the audio stream opens, the engine rounds positions to audio frames, so both readings can differ slightly even while paused.

1. **Arrangement.** Select `Ripple` on the first track, `Glass Keys`. The track ID used by the API is `keys`. The clip starts at bar 1 and occupies four bars.
2. **Piano roll.** You see 14 notes. The two-bar pattern `ripple` contains seven notes and plays twice. Click the time grid to move the shared playhead. To change a note, use Source. The piano roll currently displays notes and supports seeking.
3. **Source.** Find `clip Ripple 1:1 ripple repeat 2` and then `pattern ripple 2`. The first line places the clip. The second starts the reusable note definition. Editing the definition changes both passes of `Ripple` and also `Coda`, which uses the same pattern an octave lower.
4. **Actions.** If playback is running, pause it first. Choose `seek`, enter the arguments below in the left column, and click **Run**. The middle column shows the parameter schema and the right column shows the reply. The toolbar reads `002.01.00` at the start of bar 2 in this 4/4 project.

```json
{"beat":4}
```

Run `status` from the repository root in a second terminal. If you chose a different port, insert `--port N` before `status` with the engine's port number. Look for `track: "keys"`, `clip: "Ripple"`, and `beat: 4` in `result.status`. Seeking and selecting leave `revision` unchanged.

```powershell
.\target\debug\velto.exe status
```

## Know what gets saved

- **Source** shows an asterisk for an unsaved draft. **Validate** checks the text without writing. **Save project** submits the full draft with the revision it started from. If a newer revision arrives with different text, the window keeps the draft and disables saving. Copy the edits you want to keep before using **Discard draft and reload**, then merge them into the new text.
- **Actions** builds argument templates from the latest engine snapshot, independent of the Source draft. Changing operations or clicking **Load current values** replaces the argument text, including any old revision. A successful edit here or an **M** or **S** click can put an open draft in conflict.
- **Settings → Language** saves the local preference immediately. **Copy path** copies the settings file path. Windows using that file follow its language. This change stays outside project undo.

For the code behind these controls, follow [a mute click through the engine](codebase/ARCHITECTURE.md). If the window still shows an old arrangement after a save, see [troubleshooting](codebase/CONCERNS.md).
