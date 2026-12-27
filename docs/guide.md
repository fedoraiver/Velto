# Velto

English | [中文](guide.zh.md)

[Documentation](README.md) · [Studio tour](studio.md) · [Project home](../README.md)

Velto is a digital audio workstation prototype written in Rust. A single UTF-8 `.velto` file holds the tempo, meter, sections, notes, arrangement, sounds, and mix settings. Save the file in a text editor and the running engine reloads it. The GUI updates automatically.

**The GUI, CLI, and MCP expose the same project operations and share one live session.** Run one `velto-engine` process per open project. It handles file access, validation, undo, playback, and selection. The Bevy GUI, command-line client, and MCP bridge all send requests to that process. You can edit and preview a project from the CLI or an AI assistant with the GUI closed.

## Start Velto in PowerShell

Install a recent stable Rust toolchain with Cargo and support for the 2024 edition. On Windows, follow the [quick start](../README.md) to launch a copy of the [example project](../examples/Sketch.velto). Edits write directly to the open file.

`.\tools\Start-Velto.ps1` builds missing executables with Cargo. Use `-Project` for an existing `.velto` file, `-Port` for a free port, and `-Settings` for a `.json` settings path. Relative paths resolve from the directory where you run the command. Without `-Project`, the launcher opens the original example. The engine keeps running when you close the GUI. Press Ctrl+C in the launch terminal to stop it.

To start the programs manually instead, run the following commands from the repository root. In the first terminal, build the workspace and open a temporary copy with its own settings.

```powershell
cargo build --workspace --locked
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination "$demo.velto"
.\target\debug\velto-engine.exe "$demo.velto" --port 47351 --settings "$demo.json"
```

In a second terminal, start the GUI.

```powershell
.\target\debug\velto-ui.exe --port 47351
```

The GUI defaults to English on first launch. In the upper-right corner, choose **Settings → Language** to switch between English and Simplified Chinese. Windows that share the same local settings file update together. The language preference lives outside the project.

In a third terminal, inspect the project and move the playhead. All three programs default to port `47351`, so you can omit `--port 47351`. For multiple projects, use a different port for each engine and connect each client to the port of its project.

```powershell
$velto = '.\target\debug\velto.exe'
$OutputEncoding = [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
& $velto --help
& $velto describe
& $velto get
'{"beat":4}' | & $velto seek -
& $velto status
& $velto play
& $velto pause
& $velto stop
```

To try hot reload, find the open copy's path in `result.document.file` from `& $velto get`. Change `tempo` in a text editor and save that file. After reload, the BPM in the GUI should match `result.document.project.tempo` from a fresh `get`. In the GUI you can also inspect the arrangement and piano roll or edit the project in the source editor.

## Local settings

At startup, the engine creates the settings file if it is missing. On Windows the default path is `%APPDATA%\Velto\settings.json`. The demo above uses its own temporary `.json` file. Edit the active file and save it to reload settings automatically. Use `en` for English or `zh` for Simplified Chinese. A new file contains the following default.

```json
{"language":"en"}
```

You can also inspect the active settings and file path in PowerShell, then switch the shared configuration to Chinese.

```powershell
& $velto get_settings
'{"language":"zh"}' | & $velto set_settings -
```

If the settings file becomes invalid or is deleted while the engine is running, the engine keeps the last valid language. Check `result.settings_error`, repair or restore the file at `result.settings_file`, and wait for it to reload before switching languages again.

To reuse a settings file across sessions, you can specify a fixed path with `--settings`. For example, replace the engine command in the first terminal with this one.

```powershell
.\target\debug\velto-engine.exe "$demo.velto" --settings .\local-settings.json
```

## A complete Velto 1 project

Save this text as `Test.velto` and open it with the engine. The clip starts at bar 1 and plays the one-note pattern twice. Editing the note in `pattern test` changes both repetitions.

```text
velto 1
title "Single-note test"
tempo 120
meter 4/4
bars 2

section 1 "Preview"

pattern test 1
  note 1:1 A4 1 80  // Start on beat one and hold for one beat
end

track keys "Test tone"
  color #7E92FC
  sound sine
  gain -12
  pan 0
  clip a 1:1 test repeat 2
end
finish
```

Write one command per line. Blank lines, indentation, and `//` comments outside quoted strings are allowed. Enclose display names in double quotes. Quoted text must contain at least one non-whitespace character. It supports Unicode and the escape sequences `\"` and `\\`. IDs start with an ASCII letter or underscore and can contain ASCII letters, digits, underscores, and hyphens. Each ID can be up to 128 bytes long.

| Element | Syntax and rules |
| --- | --- |
| Header | Start with `velto 1`. Write `title`, `tempo`, `meter`, and `bars` once each in any order. Tempo ranges from 20 to 400 BPM. The meter numerator ranges from 1 to 32 and the denominator must be 1, 2, 4, 8, or 16. A project spans 1 to 4,096 bars. |
| Section | `section start_bar "name"` places a marker at the start of a bar. Each bar can have one marker. |
| Pattern | `pattern id bars` opens a block of `note` and `step` commands. Close it with `end`. A pattern spans 1 to 4,096 bars. |
| Note | `note bar:beat pitch duration [velocity]` accepts a pitch such as `C4`, `F#3`, `Bb2`, or a MIDI number from 0 to 127. Join pitches with `+` to play them together. Duration is a positive number of beats. The note must end within the pattern. |
| Step sequence | `step pitch "x... .... .... ...." [velocity]` divides the entire pattern into equal cells, ignoring whitespace. Each `x` plays for half a cell and each `.` is a rest. Both `note` and `step` accept velocities from 1 to 127, defaulting to 96. |
| Track | Open with `track id "name"` and close with `end`. Each optional property can appear once on its own line. Choose `sine`, `triangle`, `saw`, `square`, or `noise` for `sound`. Use `#RRGGBB` for `color`. Set `gain` from −90 to +12 dB, `pan` from −1 to 1, and `mute` or `solo` to `true` or `false`. |
| Clip | Inside a track, write `clip id bar:beat pattern_id [repeat count] [transpose semitones]`. The count ranges from 1 to 256 and includes the first play. Transposition ranges from −127 to 127 semitones. The full clip must fit within the project and all transposed pitches must stay within the MIDI range. |
| End of file | Include at least one track. End the project with `finish`. |

Brackets mark optional arguments. A clip accepts `repeat` and `transpose` once each in either order. Track IDs must be unique across tracks, and pattern IDs across patterns. Clip IDs must be unique within their track. A track can reference a pattern defined later in the file.

**File positions start at one. API beat offsets start at zero.** The file uses `bar:beat` positions such as `1:1` and `1:2.5`. A note's position is relative to its pattern, and a clip's position is relative to the project. In 4/4, the beat must be at least 1 and less than 5. The start of bar 2 (`2:1`) corresponds to `{"beat":4}` for `seek`. In the parsed project, `clip.start` counts beats from the project start and `note.start` counts from the clip start, including repeats. The meter denominator sets the beat unit. Tempo always counts quarter notes per minute, so at 120 BPM in 6/8 each beat lasts 0.25 seconds.

## One operation across three clients

To jump to bar 2 in a 4/4 project, each client sends the engine `{"op":"seek","beat":4}`.

| Client | How to call it |
| --- | --- |
| GUI | Open **Actions**, choose `seek`, enter `{"beat":4}` as the arguments, and click **Run**. The palette lists every operation returned by `describe`. |
| CLI | `'{"beat":4}' \| & $velto seek -` |
| MCP | Call `tools/call` with `params` set to `{"name":"seek","arguments":{"beat":4}}`. |

The CLI accepts `velto [--port N] <operation> [JSON|-]`. The argument defaults to `{}`. Use `-` to read a UTF-8 JSON object from standard input. This works well for multiline source text and avoids differences in PowerShell argument quoting. Each client supplies `op` from the operation name. Include only the operation's parameters in the arguments object.

### Operation reference

All three clients share 20 operations. Run `describe` to get the name, description, and JSON Schema for each operation in `result.tools`. A `?` marks an optional argument in the table.

| Operation | Arguments | Successful `result` or effect |
| --- | --- | --- |
| `describe` | None | Returns `version` and `tools`. |
| `get` | None | Returns `revision`, `document`, `status`, `settings`, `settings_file`, and `settings_error`. |
| `get_settings` | None | Returns the current `settings`, the active path in `settings_file`, and any diagnostic in `settings_error`. |
| `set_settings` | `language` | Sets `language` to `"zh"` or `"en"` and returns the same fields as `get_settings`. |
| `source` | None | Returns `source`, `revision`, and `error`. Use this before editing. |
| `status` | None | Returns `revision` and `status`. |
| `sync` | `since?` | Returns the same fields as `get`. When `since` matches the current revision, `document` is `null`. The response still includes `revision`, `status`, `settings`, `settings_file`, and `settings_error`. Omit `since` or supply a different revision to get the full document. |
| `validate` | `source` | Checks the text without writing it. Returns `valid: true`, the track count in `tracks`, and the bar count in `bars`. |
| `apply` | `revision, source` | Validates and saves the complete source. Use it to repair a file that failed to parse on first load. |
| `replace` | `revision, from, to` | Replaces a literal string. `from` must be nonempty and occur exactly once. |
| `set_tempo` | `revision, tempo` | Sets the tempo to 20–400 BPM. |
| `set_track` | `revision, track, mute?, solo?, gain?, pan?` | Supply at least one mix setting for the track ID. Use Booleans for `mute` and `solo`, −90 to +12 dB for `gain`, and −1 to 1 for `pan`. |
| `undo`, `redo` | `revision` | Reverses or reapplies an edit. |
| `select` | `track, clip?` | Selects a track and optionally a clip on it by ID. Omitting `clip` clears the clip selection. |
| `play`, `pause`, `stop` | None | `play` starts at the current position. `pause` holds the position. `stop` stops playback and returns to the start. To replay after reaching the end, call `stop` and then `play`. |
| `seek` | `beat` | Moves to an absolute beat offset from 0 through the project length in beats, inclusive. Fractional beats are allowed. |
| `loop` | `enabled` | Enables or disables looping over the entire project with a Boolean value. |

In `get`, `sync`, `get_settings`, and `set_settings`, `result.settings.language` is the current language and `result.settings_error` is `null` when the settings file loaded successfully.

Successful project edits, selections, and playback commands return the same fields as `status`. The `status` object contains `beat`, `playing`, `looping`, `track`, `clip`, `can_undo`, `can_redo`, and `audio_error`. The `document` object contains the file path in `file`, the `revision`, the text in `source`, the last valid project in `project`, and any diagnostic in `error`.

### Saving, conflicts, and hot reload

Check `result.document.file` with `get` before writing. This example reads the current revision and sets the tempo of the open file to 132 BPM.

```powershell
$read = & $velto source | ConvertFrom-Json
if (-not $read.ok) { throw $read.error }
if ($read.result.error) { throw $read.result.error }
@{ revision = $read.result.revision; tempo = 132 } |
    ConvertTo-Json -Compress | & $velto set_tempo -
```

- **API edits.** Read `source` and submit the returned `revision` with your edit. You can check a proposed full file with `validate` first. The engine validates the new text and checks the original file on disk before saving. If you receive `conflict`, read the latest text, merge your changes, and retry. Reusing stale text with a newer revision can overwrite someone else's work.
- **Concurrent writes.** The final disk check and the rename are separate operations. An external editor that saves between them can still lose its changes. For simultaneous edits from multiple clients, send writes through the same engine.
- **External saves.** The watcher reads the file about every 100 ms and detects same-size edits and file replacements. After two matching reads, the engine rechecks the file before accepting a change. The engine strips a leading UTF-8 BOM on read and writes changed text without a BOM.
- **Recovery.** Check `document.error`. A syntax error updates `source` but keeps the last valid `project`, or `null` if none has loaded. Repair the text in an editor or use `apply` or `replace` to produce valid source. Until then, `set_tempo` and `set_track` fail. A read error leaves the previous source in place and blocks all project writes through the API. Restore a readable file, wait for reload, then fetch `source` again.
- **Session state.** All clients share an in-memory undo history of up to 20 previous valid versions. Saving identical text leaves the revision and history unchanged. An accepted external change, including a read or syntax error, advances the revision and clears undo and redo. Restarting the engine resets the playhead, selection, and history. Saved project edits remain on disk.

### WebSocket and MCP

The engine listens on the loopback interface at `ws://127.0.0.1:47351/v1` by default. It rejects requests with an `Origin` header, including browser WebSocket connections. Send one JSON object per WebSocket text message, such as `{"op":"get"}`.

Operations default to the active settings language. Each WebSocket request can override it with a top-level `lang` field set to `en` or `zh`. For example, `{"op":"describe","lang":"zh"}` requests Chinese operation descriptions for that request only, leaving the shared settings unchanged. CLI and MCP clients can omit `lang`.

The CLI prints one JSON response per command. Success sets `ok` to `true` and puts the data in `result`. Failure sets `ok` to `false` and includes `code` and `error`. Only errors from the engine session include `revision`. Argument (`cli`), connection (`transport`), and request decoding (`bad_request`) errors omit it. The CLI exits with a nonzero code on failure.

Start the engine first. Then configure an MCP client to launch `velto --port 47351 mcp` over stdio. This example assumes the repository is in `D:\Velto`. Update `command` if you use another directory. Set the port in `args` to the one serving your project.

```json
{
  "mcpServers": {
    "velto": {
      "command": "D:/Velto/target/debug/velto.exe",
      "args": ["--port", "47351", "mcp"]
    }
  }
}
```

The MCP bridge reads and writes one JSON-RPC message per line. Include a string or integer `id` in tool requests. Notifications without an `id` never execute tools. `tools/list` returns the engine's own list of operations. For a forwarded `tools/call`, `result.content[0].text` contains the complete JSON response as a string. Operation or connection failures set `result.isError` to `true`. A malformed call, such as one missing the tool name, returns a JSON-RPC error. Connect only trusted clients because these tools can write to the project.

## Current limits

- **Audio** is limited to previewing the built-in synthesizer with up to 64 simultaneous voices. Velto has no plugin hosting, audio recording, or audio file export. The first `play` opens the audio device. If the device is unavailable, check `status.audio_error` and retry `play` after restoring the device.
- **Project size** is limited to 4 MiB per file and 16 KiB per line. A project can hold up to 1,024 tracks and 20,000 clips. The source patterns and the expanded arrangement each have a limit of 100,000 notes.
- **Persistence** covers the project text and a separate local settings file. Session state lives in memory, and external writers can still race the final file replacement as described above.

## Tests

Run the unit and end-to-end tests from the repository root. The end-to-end test requires Python 3.10 or later and uses only the standard library. It launches the engine, CLI, and MCP bridge from `target/debug` with a temporary project, a separate settings file, and a free port.

```powershell
cargo test --workspace --locked
cargo build --workspace --locked
python .\tools\e2e.py --gui
```

The end-to-end test checks the operation list, reads and writes across clients, persisted settings, external saves, syntax error recovery, revision conflicts, undo and redo, and shared transport state. With `--gui`, the test also renders egui in memory, clicks the language option, runs a seek from the Actions panel and checks both results through MCP.
