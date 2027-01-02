# Velto

English | [中文](guide.zh.md)

[Documentation](README.md) · [Studio tour](studio.md) · [Project home](../README.md)

Velto is a digital audio workstation prototype written in Rust. Each `.veltopack` contains UTF-8 project text, the resource index and any embedded files. Edit tempo, meter, sections, notes, arrangement, sounds and mix settings in **Source** or the graphical panels. Apply the draft to update the working copy, then save the package.

The GUI, CLI and MCP can share a live session. Each `velto-engine` process manages one project at a time. It handles file access, validation, undo, playback, and selection. The native egui desktop app runs in eframe and sends the same engine commands as the CLI and MCP bridge. You can edit and preview a project from the CLI or an AI assistant with the GUI closed.

## Start Velto in PowerShell

Install a recent stable Rust toolchain with Cargo and support for the 2024 edition. On Windows, follow the [quick start](../README.md) to open a copy of the [factory example](../assets/templates/Sketch.veltopack). The launcher creates `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack` only when it is missing.

In Windows PowerShell 5.1 or PowerShell 7, `.\tools\Start-Velto.ps1` builds the current workspace incrementally with Cargo. The default output is `target/debug`, with a separate build cache in `target/integration-build`. The launcher checks that Cargo built the GUI, CLI, Manager and engine with the same build ID, commit and timestamp. It verifies the copies before publishing them to `target/use`, then runs Velto there. A failed build or verification stops startup.

After deployment, double-click `target/use/velto-gui.exe` to choose a new, existing or recent project on the [start page](../README.md). The desktop contacts `velto-manager.exe` only after you choose a package. An explicit `--port` skips the start page and connects directly to the engine.

The launcher normally opens a [managed session](collaboration.md) for a [project package](project-packages.md). Use `-Create -Project .\New.veltopack` to create a new package. Opening an existing file focuses its session. To work across projects, configure `.\target\use\velto-cli.exe mcp --manager` once, bind each session and include `session_id` in subsequent requests. Use **Settings → Sessions** to manage open projects.

When upgrading a deployment that lacks `velto-manager.exe`, run the launcher once without `-UseExisting` to deploy all four programs. On later launches, add `-UseExisting` to skip the build. The launcher checks `target/use/velto-launch.json`, file hashes and build information without Cargo or the VST3 SDK. It uses the launch arguments you supply each time. If the copy is missing or damaged, rerun without `-UseExisting`. If the manifest is invalid or the directory contains unexpected files, move the directory aside first.

- If another launch holds the lock, wait for it to finish preparing the files and retry.
- If a session blocks replacement of `target/use`, reuse that copy with `-UseExisting` or save your work and stop the session from its original terminal before updating. Changing ports cannot release a file lock.
- If Cargo output is locked, stop the process holding it after saving, or set separate `CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR` paths outside `target/use`. Keep those settings for verification. The launch directory stays the same.

For a direct session, keep the launch terminal open. In a second terminal at the repository root, use `.\target\use\velto-cli.exe` for both CLI and MCP on the engine's port.

Click the Velto logo to compare the GUI and engine commits and UTC build times. The title bar flags unknown or mismatched builds. To check the Manager, run `.\velto-manager.exe --build-info` in the deployment directory. All four executables accept `--build-info` alone to print their `id`, `commit` and `built_at` without opening a window or a project. Compare the ID with `result.build.id` from `status`, `get` or `sync`. Git metadata may be unavailable in an unpacked source tree.

For a direct session on Windows x64, repeat the launch command with the original arguments in a second terminal to reopen a closed desktop. Use the actual paths if the first terminal used local variables. The running engine checks the executable path, Windows logon, build, current project, settings path, actions manifest and launch permissions through a private channel. A matching open window stays open. The original terminal still controls the engine. A headless engine, an engine with manual adapter grants, an older build or an unrelated service cannot be reused. If verification fails, check the original terminal before choosing another port. Avoid editing the same file in two sessions.

Use `-Project` to open an existing `.veltopack`, `-Settings` for a settings JSON file and `-MediaDir` for authorized media folders. Relative paths start in the caller's directory. Choose [plug-in search folders](plugin-discovery.md) in Settings. The launcher starts a direct session if you specify `-Port`, an action manifest or device or plug-in overrides. Omit `-Managed` and `-Create` when using these options. Save the package before stopping a direct engine.

In direct mode the launcher passes `--desktop` to the engine. This starts the matching GUI beside the engine executable and gives it a private pipe for [native editor shortcuts](plugin-history.md). To use these shortcuts when starting manually, append `--desktop` to the engine command below and skip the separate GUI command. A separately started GUI retains its own shortcuts.

For a direct connection without the launcher, run the engine, GUI and CLI from the same Cargo output directory, normally `target/debug`. From the repository root in the first terminal, build the workspace and open a temporary copy with its own settings.

```powershell
cargo build --workspace --locked
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\assets\templates\Sketch.veltopack -Destination "$demo.veltopack"
.\target\debug\velto-engine.exe "$demo.veltopack" --port 47351 --settings "$demo.json"
```

In a second terminal, start the GUI.

```powershell
.\target\debug\velto-gui.exe --port 47351
```

The GUI defaults to English. Use **Settings → General → Language** to switch between English and Simplified Chinese. Windows that share a settings file follow the same preference. The desktop reads translations from the resources in [assets/locales](../assets/locales/). The API schema and engine diagnostics use English.

For the direct session on port `47351` above, set `$velto = '.\target\debug\velto-cli.exe'` in another terminal. The launcher normally uses a Manager-assigned port. For that workflow, run `velto-cli session --manager`, call `list_sessions` and bind the chosen session as described in [Collaboration](collaboration.md).

```powershell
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

In the **Code** layout, open **Source → Raw source**. Edit `tempo` and choose **Save project** to apply the draft to the working copy. Check `result.document.project.tempo` in a fresh `get`, then choose **File → Save** or send `save_package` with the latest revision. `result.document.file` identifies the binary package. Never save plain text to that path.

## Use the start page and Manager on Apple silicon

Follow the [local build and verification steps](macos-app.md) to package all four programs in one `Velto.app`. Open the app for the start page or use Finder to open an existing `.veltopack` with Velto. The Manager can reuse a matching session. Use the start page to create projects. Finder never creates a file or transfers media folder approvals. If a handoff reply is lost, check **Settings → Sessions** before retrying.

Approve one external media folder per line. Trailing spaces are significant. The picker refuses folders containing line breaks. The Manager, recent projects, managed history and account keys use the home directory registered with macOS. Changing `HOME` or `--settings` cannot isolate this data. If permissions on an interrupted older workspace are too broad, preserve the package and the entire `.veltopack.workspace` directory, including the owner record and drafts. Do not change permissions, delete or overwrite the originals.

Only one engine per account can hold the realtime devices at once. Read the microphone purpose on the first input request. Arm the input again after macOS grants access. If the device, active sample rate or channel layout cannot be confirmed, refresh and select again. CoreMIDI matches direction and unique ID. Another port with the same name cannot take over a route.

Native Rust extensions require a reviewed, explicitly approved macOS arm64 `.dylib` and run inside the engine. Plug-ins run in separate workers. Use native Mac bundles or [registered AUv2 and AUv3 plug-ins](audio-units.md). Windows DLLs cannot be used. You must approve each request to open a CLAP or VST2 [native editor](macos-plugin-editor.md). This build disables VST3 editors and [ARA documents](macos-ara.md). Existing ARA bindings can still be bypassed or removed with confirmation.

## Connect directly on macOS with Apple Silicon

Use the Xcode command line tools, Git on `PATH` and a recent stable Rust toolchain. Check that `rustc -vV` reports `aarch64-apple-darwin` as the host. From the repository root, build the engine and GUI together. This example uses the default Cargo output directory and a temporary project copy, settings file and home directory.

```sh
cargo build --locked -p velto-engine -p velto-ui --bins &&
demo=$(mktemp -d) && demo=$(cd "$demo" && pwd -P) &&
cp assets/templates/Sketch.veltopack "$demo/Sketch.veltopack" &&
HOME="$demo" target/debug/velto-engine "$demo/Sketch.veltopack" --settings "$demo/settings.json" --port 47351
```

Wait for the engine to print its loopback address. In a second terminal at the repository root, connect to that port. If the engine cannot bind, choose an unused port in both commands. This direct connection skips the start page and Manager.

```sh
target/debug/velto-gui --port 47351
```

Choose **File → Save** before closing the GUI and stopping the engine. Saving changes records Git history in `$HOME/Library/Application Support/Velto/Versions`. The engine checks that the home directory and each directory below it on this path belong to the current user and disallow group and other writes. It refuses symbolic links. The example keeps history under `$demo`. To reopen the copy with its history, use the same directory and repeat just the engine and GUI commands. The `--settings` option selects preferences independently of history.

## Workspaces in managed sessions

Choose `workspace` on each `bind_session` call in a [managed session](collaboration.md). Owners and Editors who can edit directly default to `"shared"` and can opt into `"independent"`. Contributors, Reviewers and Viewers stay isolated. A display name grants no access. In a direct fixed-port session, all clients share a working copy, selection and undo history.

- **Shared workspace.** Participants see the same pending edits and use the same undo and redo stacks, even across Actors. Each connection has its own selection. Saving can publish the whole workspace's changes.
- **Independent workspace.** Edits and history stay separate from the shared workspace. To resume, authenticate as the same Actor and choose the same workspace. Another connection using that credential can choose a different workspace if authorized.

**Check your revision.** Use `get` or `sync` on the bound connection. Even when `sync` returns `document: null`, check `draft` for a new saved revision. A separate `draft_status` request returns these fields directly under `result`.

| Field | Meaning |
| --- | --- |
| `workspace`, `can_save` | Effective workspace and whether you can save the package. |
| `revision`, `dirty` | Current workspace revision and whether there are unsaved changes. Use this revision for edits, undo, review and saves. |
| `base_revision`, `shared_revision`, `behind` | Saved revision the draft is based on, latest saved revision and whether the draft has fallen behind. |

Read `shared_snapshot` to compare the saved document without switching views. If your draft is behind, call `sync_workspace` with the workspace `revision` and `preview: true`. Check `diff` and `changed`. Repeat with `preview: false` at the reviewed revision to merge the latest saved version while preserving draft edits. Use the returned `revision` for the next operation. On conflict, inspect both versions before retrying.

**Choose what happens to pending edits.** Applying Source text or a transaction changes the workspace. The engine writes those edits to the shared package only when you save or a reviewer accepts the draft proposal.

- To resume later on this machine, use `keep_draft`. Reopen the same package at the same path under the same account and workspace. An independent workspace requires a saved project ID and the original actor credential. Without a saved ID, the shared workspace can resume only on the original, unchanged file. This does not restore credentials or grants. A retained draft with edits stays `dirty`.
- To publish, choose **File → Save** or call `save_package`. Owners have `save` by default. Editors need an explicit grant. The engine rechecks permissions, the affected scope and the original package. Independent changes can merge. Conflicting edits to the same note or an external package replacement block the entire save and leave the draft available. A save with changes creates a Git commit and preserves both undo and redo. Supply an optional string `message` to describe the commit.

**Save** (default Ctrl+S) writes all pending changes to the current package. In a shared workspace this includes other editors' changes. **Save As…** (default Ctrl+Shift+S) previews the destination. When you confirm, Velto creates an independent project and switches to its window. The new project starts with empty undo and redo stacks. The original stays open with its pending changes and history. If the package was created but the window could not be activated, check **Settings → Sessions** first. **Save a copy…** has no factory shortcut. It creates an independent package and keeps you in the original project. Menu hints follow your current bindings.
- To request review, use `submit_draft`. Contributors publish this way. Each proposal version freezes one text diff. The author can update or withdraw a pending draft proposal. Review the exact version before accepting it. Acceptance excludes later edits and the reviewer's pending changes. See the [studio tour](studio.md) for review and close options.
- To start over, check `can_discard_own` and send `discard_draft` with `only_mine: true`. The engine checks again before reloading the saved version. In a shared workspace, you must be a manager and the only connected editor. All pending edits and retained history steps must be yours. Omitting the guard lets a manager discard everyone's changes in that workspace. Other workspaces keep their drafts.

**Close a managed project.** [Plug-in discovery or scanning](plugin-discovery.md) alone does not prompt for confirmation when you close Studio. Studio still asks how to handle unsaved project or Source edits. In a batch, the engine can finish the current scan, but Studio sends each request separately. Keep Studio open to scan the remaining modules.

Before closing, the verified desktop calls `check_plugin_exit` with the current `revision`. If `other_clients` is true, the engine skips the last-client check and keeps the session available. Both `blocker` and `blocker_kind` are null in that case or when the check finds no problem. Otherwise, `blocker` explains what needs attention. Use `blocker_kind` to distinguish work such as audio or MIDI recording (`work`), a failed [plug-in state check](plugin-host.md) (`plugin_state`) and a problem verifying access or the project (`verification`). The check does not disconnect MIDI ports, stop workers or write to project files.

After Studio closes normally and the last participant disconnects, the engine waits for any discovery or scan in progress. Whether the job succeeds or fails, the engine [checks the session](collaboration.md) again. As soon as it is safe, it releases the project's plug-in hosts and exits. Other projects and the Manager stay available. A standalone engine keeps its existing lifetime.

## Local settings

In **Settings → Audio devices**, choose the input, output, sample rate, buffer and channels. The engine-launched desktop can arm, monitor and [record or punch in](devices.md) without startup flags. You decide when to arm and record. System microphone permissions still apply. To share input access with other local clients, use `-AllowAudioInput` or `--allow-audio-input`. To share input and recording, use `-AllowAudioRecording` or `--allow-audio-recording` instead.

On Windows, WASAPI remains the default. To use [ASIO](devices.md), refresh devices in the verified desktop before first use after each engine start. Refreshing can load native drivers.

At startup, the engine creates the settings file if it is missing. On Windows the default path is `%APPDATA%\Velto\settings.json`. The demo above uses its own temporary `.json` file. Edit the active file and save it to reload settings automatically. Use `en` for English or `zh` for Simplified Chinese. A new file contains the following default.

```json
{"language":"en"}
```

You can also inspect the active settings and file path in PowerShell, then switch the shared configuration to Chinese.

```powershell
& $velto get_settings
'{"language":"zh"}' | & $velto set_settings -
```

Changes to the workspace, saved layouts, toolbar, shortcuts, theme, grid, and mouse behavior save automatically under `settings.desktop`. A call to `set_settings` with `desktop` replaces this entire object. Read it first to preserve any fields you want to keep. The engine also keeps up to ten recent project paths in `settings.recent` when switching projects. These preferences are independent of the project revision and undo history.

The [lane dividers](studio.md) save heights in logical points. In `desktop.theme.canvas`, `velocity_height` accepts 36 to 180 or `null` for automatic sizing. Setting `velocity_collapsed` to `true` keeps the expanded height. In `desktop.curves.lane_heights`, use the saved project ID as the outer key and the curve instance ID as the inner key. For a project without a saved ID, use the file path as the outer key. Each override accepts 72 to 2048 points. Remove an instance's entry to let the panel size it automatically using `desktop.curves.lane_height` and the available space.

Set `desktop.snap_mode` to `grid`, `relative`, `magnetic` or `continuous`. The grid interval in `desktop.grid` stays positive in beats, even for free editing. An older zero interval loads as `continuous` with a 0.25-beat display interval. See [time snapping](studio.md) for gesture behavior. Explicit API beat arguments are used as supplied.

Desktop **Undo** and **Redo** follow the order of project edits and local changes to grid spacing or snap mode, including `velto.toggle_snap`. For example, change the tempo, then change the grid. Undo once to restore the grid and again to restore the tempo. The desktop keeps up to 20 local steps. Temporary snap bypass and settings synchronization add none. Switching sessions or loading a different grid from another client clears the local steps. If you change the grid after undoing an edit, this desktop drops its previous redo steps. Other clients sharing the same history can still redo the project edit.

Discover the modes and context keys in `capabilities.time_snap`. With `ui.read`, scripts can read `ctx.ui.grid`, `ctx.ui.snap_mode`, `ctx.ui.snap` (time snapping active in this panel) and `ctx.ui.snap_bypassed` (temporary bypass). The same keys work in `when` conditions such as `snap && snap_mode == relative`. Clients can request `get_context` with `fields: ["ui"]`. The UI context can be null when no window is available.

Under **Settings → Keyboard & Mouse → Mouse**, configure **Dragging notes** and **Dragging clips** independently. In `desktop.gestures.note_drag` and `desktop.gestures.clip_drag`, **Show starting position** (`show_start`, default `true`) outlines the original placement and shows its start beat. **Show guides** (`show_guides`, default `false`) marks the proposed start and end and shows both beats. Notes use clip beats and clips use project beats. These settings change the preview only.

The ordered list `desktop.mouse_bindings` uses the same `key`, `command`, `when`, `enabled`, `priority` and optional `args` fields as keyboard bindings. For example, `{"key":"alt+double_left","command":"clip.open_piano","when":"mouseTarget == midi_clip && tool == select"}` requires Alt and a double-click on a MIDI clip with Select. See [Mouse actions](studio.md) for the conflict rules and [factory bindings](../assets/mouse.json) for target names. If the list is missing, Velto resolves the active mouse preset. Defaults apply only when there is no saved configuration. An explicit `[]` stays empty across restarts.

For the [piano roll](studio.md), set `desktop.piano_scale` on the desktop object you read. For example, `{"root":2,"mode":"natural_minor","outside":"dim","labels":"roots","spelling":"flats","snap":false}` emphasizes D minor while keeping pitch input free. The root runs from 0 (C) to 11 (B). The mode accepts the [keyboard scale names](keyboard.md) and `custom`. For a custom mode, `intervals` is an array of 12 booleans in semitones from the root, which stays enabled. Choose `normal`, `dim` or `fold` for `outside`, and `all`, `roots`, `white` or `hidden` for `labels`. For `spelling`, choose `sharps`, `flats`, `numbered` or `custom`. Custom `names` holds 12 strings from C through B. Empty names use the sharp spelling. Desktop pitch snapping leaves explicit MIDI values in API commands unchanged.

If the settings file becomes invalid or is deleted while the engine is running, the engine keeps the last valid preferences. Check `result.settings_error`, repair or restore the file at `result.settings_file`, and wait for it to reload before editing preferences again.

To reuse the same settings across sessions, specify a fixed path with `--settings`. For example, replace the engine command in the first terminal with this one.

```powershell
.\target\debug\velto-engine.exe "$demo.veltopack" --settings .\local-settings.json
```

## A complete Velto 1 project

Create a package. In **Source → Raw source**, keep its first `velto 1 id …` line and replace everything below it with the lines after `velto 1` in this example. Apply the draft. The clip starts at bar 1 and plays the one-note pattern twice. Editing the note in `pattern test` changes both repetitions.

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
| Header | Start with `velto 1` or `velto 1 id project_id`. Write `title`, `tempo`, `meter`, and `bars` once each in any order. Tempo ranges from 20 to 400 BPM. The meter numerator ranges from 1 to 32 and the denominator must be 1, 2, 4, 8, or 16. A project spans 1 to 4,096 bars. |
| Section | `section start_bar "name"` places a marker at the start of a bar. Each bar can have one marker. |
| Time map | `tempo_point id bar:beat bpm [curve]` uses `step` or `linear`. `meter_point id bar numerator/denominator` starts a new meter on a bar boundary. Both follow the header limits. |
| Pattern | Open a block of `note` and `step` commands with `pattern id bars` (1 to 4,096 whole bars) or `pattern id beats length` (a positive beat count up to 131,072). For example, `pattern fill beats 2.75` lasts 2¾ beats. Close the block with `end`. |
| Note | `note bar:beat pitch duration [velocity] [id key]` accepts a pitch such as `C4`, `F#3`, `Bb2`, or a MIDI number from 0 to 127. Join pitches with `+` to play them together. Duration is a positive number of beats. The note must end within the pattern. |
| Step sequence | `step pitch "x... .... .... ...." [velocity] [id key]` divides the entire pattern into equal cells, ignoring whitespace. Each `x` plays for half a cell and each `.` is a rest. Both `note` and `step` accept velocities from 1 to 127, defaulting to 96. |
| Track | Open with `track id "name"` and close with `end`. Each optional property can appear once on its own line. Choose `sine`, `triangle`, `saw`, `square`, or `noise` for `sound`. Use `#RRGGBB` for `color`. Set `gain` from −90 to +12 dB, `pan` from −1 to 1, and `mute` or `solo` to `true` or `false`. To keep a specific note channel on MIDI export, set `midi_channel` to a value from 1 to 16. |
| Automation point | Inside a track, put each point on its own line, for example `point gain fade 1.5 -12 linear`. Specify `gain` or `pan`, point ID, zero-based project beat, value and outgoing curve (`linear` or `hold`). A project can hold up to 20,000 points. |
| Shared curve | Put `curve_source`, `curve_point` and `curve_instance` lines outside tracks and patterns. See **Shared curves** below for the fields. The project limit includes both kinds of point. |
| Output | Inside a track, use `output @master` for the master bus (the default) or `output id` to send the signal to another track. A destination can mix incoming tracks with its own clips. Forward references are valid. Missing targets, self-connections, and cycles are rejected. |
| Sends | `send room pre bus -9` adds a parallel route named `room` to track `bus` at −9 dB. Use `pre` before gain and pan or `post` after both. `send key post bus:input 0` feeds only the sidechain of insert `input` on `bus`. |
| Inserts | `insert input 64` reserves 64 frames of latency at a named position before the fader. Inserts run in text order before both send taps. Empty slots load no effects. |
| Module network | Each [network](mixer-network.md) has one line beginning with `# velto-network` followed by a space and a compact JSON object. Use `edit_network` to keep the declaration, tracks, inserts, devices and routes in sync. |
| Clip | Inside a track, write `clip id bar:beat pattern_id [repeat count] [transpose semitones] [uid origin_track:origin_clip]`. The count ranges from 1 to 256 and includes the first play. Transposition ranges from −127 to 127 semitones. The full clip must fit within the project and all transposed pitches must stay within the MIDI range. |
| Offline plugin state | A top-level `plugin_state instance plugin version component [controller]` preserves [opaque state references](plugin-history.md). The package keeps the corresponding blobs. Audio Units use `auv2_<CID>` or `auv3_<CID>` and version 1 with a component stream only. No plugin runs. |
| Media reference | At project level, declare `media id "path" [duration_seconds]` or `media id "path" frames count sample_rate`. |
| Offline device | `plugin_device instance track slot format class_id fingerprint on` places a [device](plugin-history.md) on an insert. Choose `vst2` (nonzero unique ID, 8 hex digits), `vst3` (32 hex digits) or `clap` (case-sensitive descriptor ID in double quotes). On macOS arm64 you can also add `auv2` or `auv3`. Concatenate type, subtype and manufacturer as three nonzero eight-digit hexadecimal fields. Both cases are accepted and the class ID is normalized to uppercase. Windows retains existing Audio Units offline. Use `-` for an unpinned module and `bypass` instead of `on` to bypass it. A `// velto-plugin` comment immediately above the device can carry its display name, vendor and role. Velto checks the instance, format, class and fingerprint before displaying this name. Loading still uses the device identity. |
| Shared instrument | `instrument_part id instance track midi_channel output "name" [mixer_insert]` links a linear MIDI track to a first-slot instrument. OUT 1 uses the owner track. No part track, including the owner, may contain media clips or frozen clips. For each higher output, declare exactly one send from the instrument's auxiliary bus `output - 1` on the owner track to the part track. Use the send ID `part_<part_id>`. |
| Media clip | Inside a track, write `media_clip id bar:beat media_id offset_seconds duration_seconds [uid origin_track:origin_clip] [options]`. You can declare the source later in the file. |
| End of file | Include at least one track. End the project with `finish`. |

Brackets mark optional arguments. A clip accepts `repeat` and `transpose` once each in either order. Track IDs must be unique across tracks, and pattern IDs across patterns. Clip IDs must be unique within their track. A track can reference a pattern defined later in the file.

**Bar and beat numbers start at one. Automation points and API beat offsets start at zero.** The file uses `bar:beat` positions such as `1:1` and `1:2.5`. A note's position is relative to its pattern, and a clip's position is relative to the project. In 4/4, the beat must be at least 1 and less than 5. The start of bar 2 (`2:1`) corresponds to `{"beat":4}` for `seek`. In the parsed project, `clip.start` counts beats from the project start and `note.start` counts from the clip start, including repeats. The meter denominator sets the beat unit. Tempo always counts quarter notes per minute, so at 120 BPM in 6/8 each beat lasts 0.25 seconds.

## One operation across three clients

To jump to bar 2 in a 4/4 project, each client sends the engine `{"op":"seek","beat":4}`.

| Client | How to call it |
| --- | --- |
| GUI | Open **Actions**, choose `seek`, enter `{"beat":4}` as the arguments, and click **Run**. The palette lists every operation returned by `describe`. |
| CLI | `'{"beat":4}' \| & $velto seek -` |
| MCP | Call `tools/call` with `params` set to `{"name":"seek","arguments":{"beat":4}}`. |

The CLI accepts `velto-cli [--port N] <operation> [JSON|-]`. The argument defaults to `{}`. Use `-` to read a UTF-8 JSON object from standard input. Use standard input for multiline source text to avoid differences in PowerShell argument quoting. Each client supplies `op` from the operation name. Include only the operation's parameters in the arguments object.

For operations that share a connection, run `velto-cli [--port N] session`. Send one complete JSON object including `op` per line. Each line receives one reply. Closing standard input releases the connection.

### Operation reference

Read `result.tools` from `describe` for the current catalog, English descriptions and JSON schemas. The table includes both direct and managed sessions. `bind_session`, `list_participants`, `set_participant` and `follow_selection` require a managed session. Supply `session_id` on each routed CLI or MCP call. On a direct socket to that engine, include it only when binding. Ordinary participant snapshots omit settings, devices and private package details. A `?` marks an optional argument.

| Operation | Arguments | Successful `result` or effect |
| --- | --- | --- |
| `describe` | None | Returns `version` and `tools`. |
| `get_context` | `fields?, window?, selection?` | Read an immutable snapshot for one window or an explicit selection. |
| `query` | `entity, filter?, fields?, offset?, limit?` | Page through tracks, media references, clips, placed patterns, resources, notes, nodes, parameters, automation points or exposed actions. |
| `list_resources` | `filter?, offset?, limit?` | List project resources, current users, reference locations, content versions and protection. |
| `reuse_resource` | `revision, id, version?, track?, start?, instance?` | Restore a media reference or curve source, place a clip or curve instance, or restore an offline plugin placeholder in one undo step. |
| `protect_resource` | `revision, id, protected` | Set or clear persistent protection without changing either history stack. |
| `preview_purge_unused_data` | `revision, recursive?, include_history?` | Review unused resource IDs, dependencies, recovery references, history at risk and reclaimable bytes. Both options default to false. |
| `purge_unused_data` | `revision, preview_id, confirm_history?` | Apply only the last preview. Removing history requires separate confirmation. No undo. |
| `list_capabilities` | None | Discover permissions, condition keys, topics and limits. |
| `list_actions` | `origin?` | List registered actions and their argument schemas. |
| `describe_action` | `id, origin?` | Inspect an action by ID. |
| `execute_action` | `id, arguments?, revision?, selection?, preview?, window?, input?, ui?, origin?` | Run a built-in command, macro or trusted script. Scripts return a job number. Use `preview: true` to inspect proposed edits before saving. |
| `get_actions_status` | `job?, origin?` | Read recent jobs, results, errors and logs. |
| `cancel_action` | `job, origin?` | Cancel a pending job and discard staged edits. |
| `get_changes` | `since?, topics?, subscription?, limit?` | [Read events](events.md) after a cursor or poll a subscription. Refresh with `get` on truncation. |
| `subscribe_events` | `topics?, exclude_origin?, min_interval_ms?` | Subscribe with optional topic, origin and rate filters. |
| `unsubscribe_events` | `subscription` | Release a subscription. |
| `get` | None | Read `revision`, the event `cursor`, `document` and `status` for your view. Managed views include `draft`. Direct sessions also return `midi_ports`, `settings`, `settings_file` and `settings_error`. |
| `get_settings` | None | Returns the current `settings`, `settings_version`, the active path in `settings_file`, and any diagnostic in `settings_error`. |
| `get_keymaps` | `id?, preset?, binding?, command?, key?, keep_switches?, flatten?` | List, validate, preview or export [keyboard and mouse presets](keymaps.md). |
| `set_keymap` | `settings_version, change` | Save, clone or rename a keyboard and mouse preset. Use `scope` when switching. Use `replace` for keys, `replace_mouse` for gestures and `reset` to restore local overrides to their defaults. |
| `list_plugins` | Optional `include_preview` on Windows x64 | Read [file discovery](plugin-discovery.md) and [Audio Unit registration](audio-units.md) results. The verified desktop also receives `search_paths`, `paths_version`, `can_discover` and `audio_unit_registry`. On Windows x64 the verified desktop also receives `check_on_startup`. |
| `set_plugin_paths` | `paths_version, paths, reset?, discover?, check_on_startup?` | Verified desktop only. Replace the list with `{format,path,enabled}` rows. Folders exclude Audio Units. Use `[]` to disable all folders or `[]` with `reset: true` to restore defaults. Use `discover: true` to search after saving. On Windows x64, omit `check_on_startup` to preserve the preference. |
| `discover_plugins` | Optional `paths_version`, `startup` | Refresh VST2, VST3 and CLAP file metadata and cached results on Windows x64 or macOS arm64. Default discovery on macOS arm64 also reads AUv2 and AUv3 registration metadata. Any explicit `--vst2-dir`, `--vst3-dir` or `--clap-dir` restricts discovery to file formats. The verified desktop can search default folders directly and supply `paths_version` to reject changed settings before discovery. Other clients need local approval for default folders and must omit `paths_version` or receive `forbidden`. Only the verified Windows x64 desktop can send `startup: true` with a required `paths_version` to restore the catalog and apply the startup preference. |
| `scan_plugin` | `id, fingerprint` | Scan one module in a native child process. For Audio Units, the fingerprint covers registration metadata only. A successful scan is required even if `module_info` already lists a class. A VST2 scan creates and closes a plug-in instance. The verified desktop skips the Velto prompt. Other GUI and CLI requests need local confirmation. MCP and ordinary clients receive `denied`. |
| `list_plugin_devices` | None | List placed offline devices, unplaced snapshots and retained presets. |
| `list_plugin_editors` | None | Read `project_id`, `revision`, host `busy` status and [editor status by instance](plugin-host.md) without loading plug-ins or listing presets. |
| `list_plugin_hosts` | None | Inspect [plug-in workers](plugin-host.md), including AUv2 and AUv3 on macOS arm64. Check availability by format, `format_diagnostics`, startup status, latency in frames and `error_kind`. For a failed generation, `failed[].error` gives the original cause when available. Each instance reports `state_history` for [gesture history support](plugin-history.md), along with `can_save_state` and `state_version`. |
| `control_plugin_host` | `revision`, `instance`, `action` | Local GUI or CLI only. Use `start` (optionally `isolated: true`), `stop` (optionally guarded by `generation`) or `restart` with a failed `generation`. If `stop` returns `busy` while waiting for exit, poll `list_plugin_hosts` until that generation leaves `stopping`. Only the verified desktop skips local launch confirmation. For a running instance reporting `can_save_state: true`, pass the current `generation` to `save_state`. A new or changed snapshot adds one undo step. |
| `control_plugin_editor` | `revision, instance, generation, action` | Local GUI or CLI only. Request `open`, `focus` or `close` for a [native view](plugin-history.md) on an already running host. Check `editor_supported` for VST2, VST3 or [embedded CLAP Win32 views](plugin-host.md). On Windows, the verified desktop skips the Velto prompt when opening an editor. On macOS, CLAP and VST2 editors require separate consent each time. VST3 editors are unavailable there. VST3 `enable_auto_save` still requires local confirmation. Opt in only when `can_auto_save: true`. Changes detected on focus loss or close from Velto form one undo step. Use `disable_auto_save` to cancel or turn it off. |
| `edit_plugin_device` | `revision, action, instance?, new_instance?, track?, position?, format?, class_id?, fingerprint?, bypassed?, preset?` | [Add, place, move, copy, replace, delete, bypass or recall a preset](plugin-history.md). Only macOS arm64 can create Audio Unit instances or placeholders. Use `action: "annotate"` with `instance` to add the display comment to an older project. An unambiguous catalog match with the pinned fingerprint is required. A repeat leaves identical text unchanged. Use one device edit per transaction. |
| `set_instrument_parts` | `revision, instance, parts` | Replace one shared instrument map and its return sends. Use an empty list to detach all parts. |
| `list_audio_devices` | None | List device IDs, default rates and supported formats. In direct sessions, permitted CLI and MCP requests see cached ASIO entries. |
| `configure_audio` | `settings` | Replace local `settings.audio` preferences. A change stops active streams. |
| `set_audio_input` | `armed, input?, track?, monitor?` | Arm the selected input on a track, change monitoring or disarm. |
| `audio_recording` | `action, project_id?, revision?, input?, track?, beat?, count_in_beats?, punch?, take_id?` | [Record with an optional count-in and punch range](devices.md). Stop adds one media reference and clip in one undo step. |
| `set_settings` | `language?, desktop?, backups?, settings_version?` | Set the language (`"en"` or `"zh"`), desktop preferences or backup policy. When replacing `desktop`, include `settings_version` if either the current or replacement object contains `keymaps`. Returns the same fields as `get_settings`. |
| `collect_project` | `revision, path, media_mode?, preview_id?` | Preview a folder with copied or linked media. Repeat with the preview ID to publish it. |
| `pack_project` | `revision, path, media_mode?, preview_id?` | Preview a new `.veltopack`. A private desktop copying external media may first receive `package_access`. Review each file and exchange that token for the actual preview. Confirm the preview with identical inputs. |
| `draft_status` | — | Managed only. Read `workspace`, `can_save`, `behind`, `base_revision`, `shared_revision`, `revision` and `dirty` directly in `result`. Check `actor_id`, `can_discard_own`, `can_submit`, `can_tag`, `can_restore` and any `isolated` flag. |
| `shared_snapshot` | — | Managed only. Read the committed `document` and its shared `revision`. |
| `sync_workspace` | `revision, preview` | Preview or merge the latest saved version into the draft. Returns `revision`, `diff` and `changed`. |
| `keep_draft` | `revision` | Managed only. Retain the workspace draft locally without publishing. |
| `discard_draft` | `revision, only_mine?` | Managed only. Discard pending workspace changes and reload the saved version. Set `only_mine` to guard against discarding another editor's work. |
| `submit_draft` | `revision, title` | Managed only. Submit a fixed text diff for review and receive a `proposal_id`. |
| `update_draft_proposal` | `revision, proposal_id, version, title` | Replace your pending proposal with a new version from the current draft. |
| `withdraw_draft_proposal` | `revision, proposal_id, version` | Withdraw the specified version of your pending draft proposal. |
| `resolve_workspace_recovery` | `revision, id, action` | Verified managed desktop only. Use the current `package.recovery.id` and `restore` when allowed, or `discard` to back up the workspace and open the saved version. |
| `save_package` | `revision, message?` | Check the original package and write the authorized workspace changes. Saving changes creates a Git commit. `message` is a string. |
| `relink_media_link` | `revision, path, source` | Repair a managed link to an authorized original with the same bytes. |
| `bind_session` | `session_id, actor, credential?, workspace?` | Join as a new Viewer or authenticate with an Actor credential. Choose `"shared"` or `"independent"` per connection. See [collaboration](collaboration.md). |
| `list_participants` | — | Read connected participants and their grants. |
| `set_participant` | `actor_id, role, tracks?, capabilities?` | Replace a grant or revoke access. Contributors require at least one track. Editors need an explicit `save` grant to publish directly. An empty capability list removes all capabilities. |
| `follow_selection` | `follow, client_id?` | Follow a connected client, defaulting to the desktop, or return to an independent selection. |
| `merge_transaction` | `revision, edits, preview?, base?` | Preview for a dependency token. Commit the same edits and original revision with that token. |
| `propose_transaction` | `revision, edits, title` | Save a proposed change and its diff without editing the project. |
| `list_proposals` | — | For `kind: "draft"`, read `version`, `diff`, `shared_revision`, `stale`, `can_accept` and `can_reject`. The `edits` list is empty. The `versions` array shows the revisions of the proposal you may inspect. |
| `resolve_proposal` | `revision, proposal_id, accept, version?` | Use the reviewer's workspace revision. Pass the reviewed proposal `version` (unsigned 64-bit integer, required after the first draft version). Acceptance rechecks both grants, the saved revision, source and diff. Rejection leaves the package unchanged. |
| `list_changes` | — | Inspect authors, transactions, affected objects, dependencies and reasons that prevent undo. |
| `undo_change` | `revision, transaction_id?, actor?` | Reverse one eligible change from `list_changes`. Returns its transaction ID in `undone` and the original edit in `history`. |
| `list_transactions` | — | Returns `revision` and `transactions`. Each row has a numeric `id`, `actor_id`, `name` and a Boolean `applied`. |
| `list_commits` | — | Returns `commits` with a string `id`, `message`, `author`, `committer` and an array of tag names in `tags`. |
| `revert_transaction` | `revision, transaction_id, preview, resolutions?` | Preview or apply a reversal of a workspace transaction by numeric ID. |
| `revert_commit` | `revision, commit, preview, resolutions?` | Preview or apply a reversal of a saved Git commit by string ID. Both reversal operations return `revision`, `diff`, `conflicts` and `changed`. |
| `set_snapshot_tag` | `name, commit` | Set a named backup tag to a commit ID. Use `commit: null` to delete the tag. |
| `restore_snapshot` | `revision, commit, preview` | Preview or restore the snapshot at a Git commit ID. |
| `realtime_status` | — | Inspect device ownership and sleep blockers. |
| `set_realtime_mode` | `mode` | Select `foreground`, `background`, `realtime` or `sleeping`. |
| `list_backups` | None | List local snapshots across projects, newest first. Each entry in `backups` has `id`, `file`, `project_id`, `id_persisted`, `revision` and `created_ms` (Unix milliseconds). |
| `recover_backup` | `revision, id, path` | Write a verified copy with a new project ID. Returns the current revision and destination path. Keeps the active session and history unchanged. |
| `persist_project_id` | `revision` | Save the current temporary ID in the header. Leave an existing ID unchanged. |
| `save_template` | `revision, id` | Save source under a new template name. Use `pack_project` instead for active or retained media. |
| `list_templates` | None | Return the sorted array of template IDs in `templates`. |
| `new_from_template` | `revision, id, path` | Create a new `.veltopack` and return its absolute path without switching sessions. |
| `source` | None | Returns `source`, `revision`, and `error`. Use this before editing. |
| `status` | None | Returns `revision` and `status`. |
| `sync` | `since?, view?, cursor?, catalog?` | Returns the fields visible to you in `get`. When `since` matches your view revision, `document` is `null` and managed views still include `draft`. Direct sessions still report `media_generation`, `backup_error` and `settings_version`. Passing a desktop `view` adds `automation`. Omit `since` or supply a different revision for the full document. |
| `validate` | `source` | Checks the text without writing it. Returns `valid: true`, the track count in `tracks`, and the bar count in `bars`. |
| `source_language` | `method, source?, version?, offset?` | Inspect a draft. Call `initialize` for limits and methods. All other methods require the complete text and its client version. |
| `apply` | `revision, source` | Validates the complete source and updates the working copy. Use it to repair a file that failed to parse on first load. |
| `replace` | `revision, from, to` | Replaces a literal string. `from` must be nonempty and occur exactly once. |
| `set_tempo` | `revision, tempo` | Set the initial tempo between 20 and 400 BPM. |
| `edit_time_map` | `revision, initial_meter?, changes?` | Replaces the initial meter or edits tempo and meter points, together in one undo step. |
| `convert_time` | `beat?, seconds?, frame?, bar?, beat_in_bar?, sample_rate?, clip?, local_seconds?, source_seconds?, source_frame?` | Converts one position without changing the playhead or project. |
| `set_track` | `revision, track, mute?, solo?, gain?, pan?` | Supply at least one mix setting for the track ID. Use Booleans for `mute` and `solo`, −90 to +12 dB for `gain`, and −1 to 1 for `pan`. |
| `set_key_map` | `revision, track, instance?, map` | Replace the key map of a track or one instrument instance on that track in one undo step. |
| `edit_track_version` | `revision, track, action, version?, name?` | Create, duplicate, activate, rename or delete a [track version](track-versions.md). Only the active version supplies editable clips. |
| `edit_parameter_macro` | `revision, change` | Define a [parameter macro](parameter-macros.md). Set its base value with `set_parameter` at `macro:<id>`. Submit one macro operation per transaction. |
| `edit_modulation` | `revision, modulation` | Replace the [modulation graph](modulation-vca.md). Inspect the readings in `status.modulation`. |
| `edit_vca` | `revision, action, id, name?, tracks?, gain_db?, mute?, paused?` | Manage a VCA group. Record gain points at `vca:<id>:gain`. |
| `reset_levels` | `project, track?` | Reset the [held readings](level-meters.md) for a stable track ID or omit `track` for Master. Requires global transport access in managed sessions. Leaves undo history intact. |
| `set_midi_chain` | `revision, track, processors` | Replace up to 16 MIDI processors. An empty array clears the chain. The original notes and recordings remain intact. |
| `retrospective_midi` | `action, project_id?, revision?, track?, clip_uid?` | [Retrospective MIDI](retrospective-midi.md) requires a direct connection. `status` and `clear` take no other fields. `recover` requires project ID, revision and track. `prepend` also needs the recovered clip UID on the same connection. Each edit is one undo step. |
| `set_retrospective_midi` | `settings` | Verified direct desktop only. Set `enabled`, `buffer_minutes` and `pause_seconds`. Disabling clears private input. |
| `preview_music_xml` | `revision, path` | Preview uncompressed UTF-8 partwise MusicXML up to 4 MiB. All four [score commands](studio.md) accept local absolute paths and resolve relative paths from the project directory. |
| `import_music_xml` | `revision, path, fingerprint` | Use the preview fingerprint to replace the arrangement in one undo step. A changed file or insufficient history capacity blocks replacement. |
| `export_music_xml` | `revision, path` | Write a new MusicXML file without overwriting an existing file. |
| `export_score_print` | `revision, path, track?` | Write a new HTML score. Opening the file and printing each require an explicit choice. |
| `preview_media_relink` | `revision, directory` | Search an authorized absolute directory for [missing media](batch-relink.md). The private preview expires after 120 seconds. |
| `poll_media_relink`, `cancel_media_relink` | `preview_id` | Read or cancel the preview on the originating connection. |
| `apply_media_relink` | `revision, preview_id, choices` | Select candidates by one-based number. Omitted IDs are skipped. Shared links need one consistent choice. |
| `separation` | `action` and its fields | Use [source separation](separation.md) from a verified desktop with explicit approval. Import only selected stems. `edit_clip` can mute the original placement using `muted`. |
| `list_plugin_trust`, `revoke_plugin_trust` | See `describe` | Manage [local trust](plugin-host.md) from the verified Windows x64 desktop. Managed sessions also require global plug-in and file grants. Changes stay outside project history. |
| `list_chain_presets`, `save_chain_preset`, `preview_chain_preset`, `apply_chain_preset` | See `describe` | Review [insert mappings](chain-presets.md) before appending a preset. Applying a confirmed selection adds one undo step. Approval to start a plug-in is separate. |
| `get_parameter` | `address, beat?` | Read `revision`, the `parameter` descriptor, `beat` and `value`. Track, media clip, VCA gain and hosted plug-in automation accept a zero-based beat. Omit `beat` for macros. |
| `set_parameter` | `revision, address, value, record_at?` | Set a writable address from the parameter query. Use `record_at` only for track gain or pan, VCA gain or media clip gain. It records a point and preserves the base value. |
| `edit_plugin_parameter` | `revision, address, version, binding_id, change` | [Edit a simulated curve point or module order](adapters.md) by stable ID. Copy `version` and `binding_id` from the field's `edit` descriptor. |
| `edit_automation` | `revision, address, action, point_id?, beat?, value?, curve?` | Use `add`, `update` or `delete` for a track gain or pan point, a VCA gain point or a media clip gain point. |
| `edit_curves` | `revision, changes` | Apply source and instance edits together in one undo step. |
| `sample_curve` | `address, beat?, note_id?` | Read the native value, domain, position and active instance. Use a note occurrence ID for velocity, or both beat and ID for note-specific MIDI or mock expression. |
| `preview_curve_import` | `input, options?, targets?` | Preview [PNG contours, SVG paths, numeric samples or brushes](curve-io.md) and prepare one `edit_curves` batch. PNG requires a local file path. |
| `preview_curve_transform` | `transform` | Quantize, resample or step native points. Inspect same-beat conflicts and errors without saving. |
| `export_curve` | `source, format, path?, interval?` | Export a source ID or inline shape as text, a new file or a reusable brush. |
| `edit_track` | `revision, action, track?, name?, color?, sound?, position?, output?, group?` | Add, update, duplicate or delete a track. Positions are zero-based. Use `@master` for direct master output. For `action: group`, supply a [group edit](track-groups.md) in `group`. |
| `edit_routing` | `revision, track, kind, action, id?, target?, tap?, gain_db?, position?, latency_frames?` | Add, update or delete a send or insert. Each change supports preview in a transaction and undo. |
| `edit_network` | `revision, network` | Create, replace or remove one complete [module network](mixer-network.md) in one undo step. The edit never starts or reloads a plug-in. |
| `edit_media` | `revision, action, id, path?, duration_seconds?, frames?, sample_rate?, placement?` | Add, relink or remove an unused reference. A direct external add accepts `placement` with `track` and zero-based `start` in beats. |
| `check_media` | `revision, id?` | Check file metadata for one reference or all references. Returns `revision` and `items` with `id` and `state`. |
| `prepare_media` | `revision, id, action, path?, fingerprint?` | Load or unload one read-only source for this session. Load requires the exact current source path and access to its contents. Returns `revision`, `id`, `prepared` and, on load, `frames`, `sample_rate` and `fingerprint`. |
| `read_media_peaks` | `revision, clip_uid, start, end, columns, offset?, limit?, media_generation?` | Read one page of signed source extrema for a media placement in project beats. Uses only the prepared session copy. |
| `consolidate` | `revision, clips, start, end, path, sample_rate?` | Queue selected media clip UIDs as one WAV. Returns one ID in `jobs`. Check `status.exports[].consolidation` for the replacement result. |
| `freeze_track` | `revision, track, sample_rate?, request_plugin_hosts?` | Freeze the active placements into the open package. Only a direct local GUI or CLI can request [separate host approval](hosted-freeze.md). Returns one job ID in `jobs`. |
| `thaw_track` | `revision, track` | Restore the original placements in one undo step. Keep the WAV and media resource. |
| `edit_clip` | `revision, action, track, clip?, start?, end?, at?, length?, bars?, target_track?, transpose?, media_id?, offset_seconds?, duration_seconds?, offset_frames?, duration_frames?, gain_db?, fade_in_seconds?, fade_out_seconds?, fade_in_shape?, fade_out_shape?, reverse?, muted?, envelope?, pitch_semitones?, stretch_ratio?, warp?, warp_edit?, other_clip?, shape?` | Add, update, duplicate, delete, trim or split a clip. Slip or crossfade media. Move or copy across tracks with `target_track`. Transpose MIDI clips in semitones. |
| `edit_note` | `revision, action, track, clip, note_id?, note_ids?, index?, indices?, scope?, start?, midi?, length?, velocity?, grid?, range?` | Add, update, duplicate, delete or quantize notes in a placement or shared pattern. Split selected note instances. |
| `preview_transaction` | `revision, edits` | Validate a batch and return its proposed `source` and `project` without saving. |
| `transaction` | `revision, edits, name?` | Apply the batch as one undoable edit. The optional string `name` identifies the step in history. |
| `undo`, `redo` | `revision, transaction_id?` | Reverse or reapply one step. Managed clients other than the verified desktop must specify the matching `status.undo_id` or `status.redo_id`. Returns `revision`, `status` and `history`. |
| `select` | `track, clip?` | Selects a track and optionally a clip on it by ID. Omitting `clip` clears the clip selection. |
| `play`, `pause`, `stop` | None | `play` starts at the current position or starts over if the playhead is at the end. `pause` holds the playhead and arrangement while sounding notes finish their duration and release. Resuming does not retrigger them. `stop` cuts the sound and returns to the start. |
| `stop_sounds` | `track?` | Cut current sounds across all tracks or on one track. Transport state, position and future attacks stay intact. Omit `track` for all tracks. Unknown IDs and null are rejected. Both scopes require global transport permission in managed sessions. A full command queue returns `busy`. Scripts use `transport.write` with `ctx.actions.stop_sounds()` or `ctx.actions.stop_sounds("track3")`. |
| `seek` | `beat` | Moves to an absolute beat offset from 0 through the project length in beats, inclusive. Fractional beats are allowed. |
| `loop` | `enabled` | Enable or disable the current loop region. The default region covers the project. |
| `set_transport` | `metronome?, loop_start?, loop_end?, master_gain?` | Supply at least one value. Set the metronome on or off, the loop boundaries in beats, or the master gain from −90 to +12 dB. Set `loop_end` to 0 to follow the project end. |
| `export_wav` | `path` | Queue the whole mix at 48 kHz. |
| `queue_exports` | `revision, outputs, start?, end?, sample_rate?, format?, bit_depth?, loudness?, realtime?, realtime_input?, priority?, request_plugin_hosts?, tail_frames?` | Queue aligned [stereo files](export-formats.md). Read the returned `jobs` IDs in request order. |
| `cancel_export` | `job` | Cancel one pending job before the worker begins publishing its file. |
| `retry_export` | `job, path?, priority?` | Retry a failed or cancelled mix or stem using the same ID, snapshot and range. Submit a fresh request for consolidation or freeze. |
| `import_midi` | `revision, path` | Replace the arrangement with MIDI notes, controls and the time map. Undo once to restore it. |
| `import_midi_controls` | `revision, path, track, beat?, from_beat?, channel?` | Add control curves to an existing track in one undo step. Keep notes and timing. |
| `export_midi` | `path` | Write all tracks to a new Standard MIDI File. |
| `midi_input` | `action, source, window?, trigger_id?, target?, targets?, channel?, note?, notes?, velocity?, controller?, value?, release_value?, program?, time_us?` | Send live notes and controls on this connection. Required fields depend on the action. |
| `midi_recording` | `action, project_id?, revision?, targets?, input_port?, beat?, count_in_beats?, follow_transport?, loop_range?, overlap?, take_id?, time_us?, events?` | [Record MIDI](midi-recording.md) independently or follow playback and loops. Stop or commit saves the take in one undo step. |
| `list_midi_ports` | — | Refresh [MIDI ports](midi-ports.md) and routes available to the caller. Other clients only see ports explicitly shared at startup. |
| `connect_midi_port` | `port, targets?, automatic?` | Connect a port. Omitted input targets or `[]` monitor only. Only the verified desktop may use `automatic` to recheck eligibility and restore a route. |
| `remember_midi_input` | `port, targets, reconnect` | The verified desktop saves a uniquely named input and its route. Set `reconnect` to `false` to retain the route and disable reconnection. |
| `disconnect_midi_port` | `port` | Release held messages, close the port and remove its output routes. |
| `read_midi_events` | `since, limit?` | Read up to 256 input events before routing. Resume at `cursor` or start at `head` for new input only. Check `streams` for current connections. Each stream measures time in microseconds. |

When `get`, `sync`, `get_settings` or `set_settings` returns settings, check `result.settings.language` for the current language. If the settings file loaded successfully, `result.settings_error` is `null`.

Project edits, selections and playback commands include session state in `result.status`. Check `beat`, `playing`, `looping`, `loop_start`, `loop_end`, `metronome` and `master_gain` for transport state. `track` and `clip` show the selection. Check `audio_error` for playback problems and `can_undo` and `can_redo` for project history. `undo_id` and `redo_id` give the transaction IDs of the next steps in the current workspace, or `null` for an empty stack. Stereo levels appear in `peaks` for the master and `track_peaks` in project track order. The `document` object contains the file path in `file`, the `revision`, the text in `source`, the last valid project in `project`, and any diagnostic in `error`.

Review the code and manifest before enabling actions. If the manifest contains no Rust actions, use the launcher's `-Actions <manifest>` or the engine's `--actions <manifest>`. For any Rust action, compute the SHA-256 of the complete reviewed manifest. Start the local engine directly with `--actions <manifest> --approve-rust-extensions <manifest_sha256>`. Native libraries run inside the engine. A `process` extension runs in a new program for each call. Both have your account's file and network access. The `extensions` field of `describe` lists approved MCP tools. The desktop publishes focus and selection for each window via `sync.view` and requests changes using `cursor` and `catalog`. The MCP bridge sets the origin to `mcp` and rejects desktop snapshots. See [Automation](automation.md) for examples and limits.

### Check a Source draft

In **Source → Raw source**, hover over highlighted text for syntax help or the declaration line of a referenced ID. With no text selected, place the caret after a partial command or ID and choose **Complete**. Accepting a suggestion edits only the draft. Click the first diagnostic to select its line. For drafts larger than 256 KiB, live analysis pauses. Use **Validate** to check the text.

Even managed participants with read-only access can call `source_language` on a supplied snapshot. The operation accepts no path, opens no referenced files and retains no buffer. It leaves the working copy, revision, playback, selection and undo history unchanged. The built-in action `velto.source_language` declares `project.read` permission and `undo: "none"`.

- Send only `{"method":"initialize"}` to discover `protocol` (1), `sync` (`full`), `methods`, `offset_encoding` (`utf-8`), `line_base` (1), `max_bytes` (4 MiB) and `max_line_bytes` (16 KiB).
- For every other method, send the whole `source` and an unsigned 64-bit client `version`. Discard replies whose echoed `version` no longer matches your draft. It is independent of the project `revision`. `open`, `change` and `diagnostics` return `diagnostics` containing either no entries or the first parser error with `line`, `start`, `end` and `message`.
- Only `completion` and `hover` take `offset`, and both require it. Count UTF-8 bytes from zero, including any BOM and original line endings. Use a character boundary. All ranges include `start` and exclude `end`. Line numbers start at 1. Missing snapshots or versions, invalid offsets and drafts over 4 MiB fail with `invalid`.
- `completion` returns `items` with `start`, `end` and replacement `text`. `hover` returns `hover` with `start`, `end`, `signature` and a nullable `declaration_line`. With no match, the list is empty or `hover` is `null`.

Try this in a direct session. The second call suggests `bars` for bytes [8, 11). See [Automation](automation.md) for the same request over MCP.

```powershell
'{"method":"initialize"}' | & $velto source_language -
'{"method":"completion","source":"velto 1\nbar","version":7,"offset":11}' | & $velto source_language -
```

### Project identity

Read `project.id` and `project.id_persisted` from `get_context` or the same fields in `document.project` from `get`. `document.file` is the path to the binary package. A header such as `velto 1 id demo_42` keeps the ID across renames, moves and restarts. Preserve the header when replacing the full source. Velto rejects a different project identity inside an open package.

With plain `velto 1`, the engine assigns a temporary ID. The first successful **Save** writes that same ID to the package without adding an undo step. Undo and redo still cover your edits and keep the saved identity. Until then, reopening an unsaved package can produce a different ID. Clients can explicitly call `persist_project_id` with the current revision. The header edit is reversible until the ID is saved.

`open_session` (`create: true`), `new_from_template`, `collect_project` and `pack_project` each write a fresh project ID. A copy keeps the original track IDs, media IDs, clip UIDs and note IDs. Store `(project.id, media.id)` for a source and `(project.id, clip.uid)` for a placement. Relinking changes the source path and keeps both identities. Deleting references, undoing edits, clearing history or dropping old revisions leaves the files in place. Copying a file outside Velto preserves any ID in its text. IDs do not grant permissions.


### Project resources

Open **View → Resource Manager** to [find users, reuse resources and preview a purge](studio.md). The desktop action is `velto.resources`. It has no default shortcut.

Call `list_resources` with `{"filter":{"unused":true}}` to find resources with zero current users. The response includes `project_id`, `revision`, `resources`, `offset` and `total`. The default page contains up to 100 rows. Choose a `limit` from 1 to 500. For selected fields use `query` with `entity: "resources"` and read `items`.

- Each row has an `id`, `name`, `kind`, selected `version`, retained `versions`, logical `size_bytes`, `users`, `references`, `in_source`, `unused` and `protected`. Each placement counts once, including a repeating clip. References give the instance ID and one-based source line. Clip references also include the track, local clip ID and start beat. History, backups and protection do not increase the user count. Different resources can share the same stored bytes.
- To place a pattern, send `reuse_resource` with `{"revision":42,"id":"pattern:riff","track":"keys","start":4}`, substituting the current revision and IDs. The engine restores a missing definition and inserts a new clip. An existing definition must match the requested version. If the project now has a different meter numerator, Velto converts the restored pattern's local bars to keep the same beat offsets and length. The original version stays available. To reuse a [plugin snapshot](plugin-history.md), pass its returned ID and a fresh `instance` instead of `track` and `start`. Identical plugin identifiers, state format versions and streams share one immutable resource. Editing a bound instance selects another snapshot. Reuse never binds or loads a plugin.
- For media and shared curves, call `reuse_resource` with the current `revision`, an ID such as `media:voice` or `curve_source:rise`, and optionally a retained `version`. This restores the declaration under its original ID. If that version is already in the text, the declaration stays unchanged. Remove a different live version and its uses before restoring an older one. New media, new curve sources and detached copies need fresh IDs even after deletion or undo.
- To place media in the same step, add `track` and optionally `start` in project beats. The defaults match `edit_clip` on add. To place a curve, supply the same `instance` object as in `edit_curves` with `add_instance`, including the matching source ID. Each clip UID or curve instance ID counts once. Changing a placement or its transform leaves the source version intact.
- A media version records the path and declared bounds. Package members keep relative paths on reuse. Media bytes count separately from resource blobs. Templates and backup recovery reject active or retained media because the snapshots lack those bytes. Use `pack_project` to preserve them. A curve version includes length, points, handles and boundary values.
- After `audio_recording` stops and saves a take, use its `resource_id` and `resource_version` to find the original recording. Each entry in `media_versions` gives the version, `duration_seconds`, `frames` and `sample_rate` in Hz. Undeclared bounds are null. Clip references give the source offset and duration in seconds and, when available, a half-open `source_frames` range. Use `{"filter":{"recording":true}}` for selected take versions. After a relink, `recording_version` still identifies the original version for reuse. Imports and older projects without this marker have a null `recording_version`. Neither the marker nor the filename grants permission to change the file.
- Each plugin preset counts one user per state declaration. A placed user includes its track, slot, zero-based insert position and bypass flag. An unplaced state still counts once. `list_plugin_devices` returns the same resource rows under `presets`. Use `preset` and `preset_version` on a device or unplaced state to find its snapshot. Scripts need `plugins.read` in addition to `project.read` for placement, state format and stream details, including in a purge preview.
- Call `protect_resource` with the current revision, resource ID and `protected: true` to keep a resource protected even while unused. Pass `false` to clear the mark. A change advances the revision and leaves the source and both history stacks intact. Repeating the same setting has no effect. Velto refuses to clear protection when another file shares the project ID in the same directory.
- A trusted Python action with `project.read` can call `ctx.list_resources(filter={"unused": True})`. Invoke `velto.reuse_resource` or `velto.protect_resource` through `ctx.actions.invoke` in a separate non-preview action with `project.read`, `project.write` and `actions.invoke`. The engine checks the original revision. No operation accepts a resource path or raw plugin bytes.

Removing the last placement, undoing an import or clearing history leaves the resources available. The package stores retained versions and protection flags in its `.velto-resources` index. Use `pack_project` to create an independent copy with a new project ID and the retained resources. Purging a reference never deletes the external original.

### Purge unused data

1. Call `preview_purge_unused_data` with the current `revision`. Review `candidates` and each entry in `resources`. A zero user count alone does not make a resource eligible. The `reasons` codes are `unused`, `in_use`, `protected`, `history`, `backup` and `dependency`. Current users and protection always prevent removal.
2. Compare `dependencies`, `recursive_dependencies` and `shared_dependencies`. One pass selects unused resources with no remaining parent at the start. Set `recursive: true` to include children as their last parent is removed. Patterns and plugin states have only content blocks as dependencies, so both modes yield the same candidates for them. Blocks may belong to other projects and always stay on disk. `reclaimable_bytes` counts only the reduction in source and manifest bytes.
3. Check `history` and `backups` per resource. A verified backup keeps an independent copy. An interrupted copy blocks matching resources. Unknown or corrupt dependencies and ambiguous ownership stop the operation. Ordinary cleanup preserves distinct undo and redo states. If cleanup makes adjacent states identical, one undo or redo moves directly to the next different text. To consider dropping history, preview again with `include_history: true`. Review `affected_history` carefully. Each entry such as `undo:1` or `redo:2` identifies a **whole project state**, counting from the next undo or redo. Losing a state can also remove access to unrelated edits at that step.
4. Send `purge_unused_data` with the returned `revision` and `preview_id`. If `affected_history` is nonempty, also pass `confirm_history: true` to discard those states. This permanently removes the selected definitions and all their retained versions from this project. It leaves backups, templates and external originals intact. Read `purged`, `reclaimed_bytes`, `affected_history` and the resulting `revision`. An empty purge leaves the revision unchanged. Only the session's latest preview is valid. After a conflict, preview again and check the new result.

For a trusted Python action, queue `ctx.actions.invoke("velto.preview_purge_unused_data", recursive=True)` alone with `project.read`, `backups.read` and `actions.invoke`. Read the completed task's `purge` field. After review, a separate invocation can queue `ctx.actions.invoke("velto.purge_unused_data", preview_id=token)` with the additional grants `project.write` and `resources.purge`. Both calls use the starting revision and require a normal script run outside script preview.

### Tempo ramps and meter changes

Click the time signature beside **BPM** in Transport. Choose **Initial meter** to edit bar 1 or **From bar** to start a change at the bar where you opened the dialog. An existing change at that bar keeps its ID. At the project end the dialog uses the last bar. In a narrow window, look under **More controls**.

For 7/8, set the numerator to 7 and denominator to 8. Enter `2+2+3` in **Groups** to mark beats 1, 3 and 5. Leave **Accents** blank to accent those beats or enter `3+2+2` to accent 1, 4 and 6. Each list must contain positive integers totaling the numerator. With both fields blank, only the downbeat is accented. Click **Apply time map**. Grouping changes ruler marks and metronome accents without moving notes or changing velocities.

MIDI files store each meter in a standard time signature message. When the accent interval is regular and fits the MIDI clock field, Velto writes that interval. Otherwise it writes one denominator beat per click. A Velto sequencer-specific message preserves the exact lists on reimport. Other editors may discard this message. Without it, Velto infers uniform groups when a click spans several whole beats and divides the bar evenly.

The header accepts `meter 7/8 groups 2+2+3 accents 3+2+2`. Both options also work on a change such as `meter_point bridge 5 7/8 groups 2+2+3`. The arrangement, piano roll, embedded curves and step pages follow project bars. A placement can start or end partway through a bar. Note edits still use offsets from the clip start.

Open **Transport → Time map**. The graph shows the saved tempo against quarter notes, with vertical lines at meter changes and the playhead. Use **+ Tempo point** to set a target BPM, bar and beat. Check **Linear ramp** to reach that BPM gradually. Leave it clear for a jump. Use **+ Meter change** to choose a bar and time signature. **Apply time map** commits the draft in one undo step. The editable BPM and Tap Tempo still set the initial tempo. The second BPM readout follows the playhead.

Try these top-level lines in a project with at least four bars, an initial tempo of 120 BPM and a 4/4 header.

```text
tempo_point rise 2:1 180 linear
meter_point compound 3 6/8 groups 3+3
tempo_point return 4:1 120 step
```

The first four beats accelerate from 120 to 180 BPM. Bar 3 starts at beat 8. Its six eighth notes span three quarter notes, so bar 4 starts at beat 14 and quarter note 11. At this boundary the tempo returns to 120 BPM. A ramp varies BPM linearly with quarter-note distance, including across denominator changes. Elapsed seconds integrate the changing beat duration. A step holds the previous BPM until the target. The final tempo continues to the end.

- **Positions.** Meter changes take effect on the first beat of bars 2 through `bars`. Tempo points must follow `1:1` and may reach beat 1 of the bar just past the last bar. IDs are unique across both kinds. Use at most 16,384 points, one per kind at a given position. Sections, tempo points and clip starts stay at their written bar positions. A meter edit fails if it invalidates a position or leaves a clip past the project end.
- **Patterns.** A reusable pattern always counts local bars using the header numerator. Its notes and repeats retain their lengths in beats. At each placement, the active denominator determines how long each beat lasts. For `edit_clip`, `bars` sums the widths of consecutive project bars starting with the bar containing the placement. Use `length` for an exact beat count.
- **Conversion.** For a project position, pass exactly one of `beat`, `seconds`, `frame` or `bar` to `convert_time`. Only `bar` accepts `beat_in_bar` (default 1). Offsets in beats, seconds, frames and quarter notes start at zero. The response includes all positions, `revision`, `sample_rate`, `quarter`, `tempo` and `meter`. The sample rate defaults to 48000 Hz. Choose a rate from 1 to 768000 Hz that gives the project at least one frame. Frames round to the nearest absolute sample. A frame at a whole beat or tempo change maps back to that boundary, including the exact end. Other frames use seconds equal to the frame index divided by the rate. Negative, nonfinite and out-of-project inputs fail.
- **Editing.** Pass `initial_meter` as `{"meter":[7,8],"groups":[2,2,3],"accents":[3,2,2]}` to replace the header meter, including its grouping. Supply `initial_meter`, `changes` or both. You can edit up to 16,384 distinct IDs in `changes`. Without `initial_meter`, include at least one change. Use `add` with `bar` and either `meter` or `tempo`. A tempo point accepts `beat_in_bar` and `curve` (default `step`). Use `update` with the ID and changed fields, or `delete` with only the ID. The engine checks the final map, so a single request can move a point and change its bar's meter. A failed or unchanged edit adds no undo step.
- **Grouping.** Meter changes accept the same optional `groups` and `accents` arrays as the header. On update, omitted fields keep their values and `[]` clears a list. Read the stored lists in `project.time_map.initial_grouping` and on each entry in `project.time_map.meters`. The `convert_time` response includes `groups` and the effective `accents` at the requested position.
- **Scripts.** With `project.read`, inspect `ctx.project.time_map` and call `ctx.convert_time(bar=3)` on the invocation revision. Time conversions and event pages share a limit of 64 reads per job. With `project.write`, call `tx.edit("edit_time_map", changes=changes)` inside a transaction.

The CLI and MCP take the same arguments. For example, apply the following to a fresh copy of the four-bar project before adding the lines above.

```powershell
$revision = (& $velto get | ConvertFrom-Json).result.revision
@{ revision = $revision; changes = @(
    @{ action = 'add'; id = 'rise'; bar = 2; tempo = 180; curve = 'linear' }
    @{ action = 'add'; id = 'compound'; bar = 3; meter = @(6,8); groups = @(3,3) }
    @{ action = 'add'; id = 'return'; bar = 4; tempo = 120 }
) } | ConvertTo-Json -Depth 5 -Compress | & $velto edit_time_map -
'{"bar":4,"sample_rate":44100}' | & $velto convert_time -
```

### Curve quantization previews

The [quantization protocol](quantize.md) previews timing and native values independently, reports same-beat conflicts and supports fixed-grid resampling and stepped curves. These Rust calculations use the project's time map and leave the project unchanged.

### Tap tempo

Click **TAP** on the transport strip to open or raise the floating **Tap tempo** window. This click adds no tap. Press the large **TAP** inside once per quarter note. The factory **T** shortcut and a **Tap tempo** action added to the toolbar each open the window and count a tap immediately. Rebind `velto.tap_tempo` under **Settings → Keyboard & Mouse → Keyboard & Layers**.

The estimate appears after two taps. Five taps 500 ms apart give 120 BPM. **Restart tapping** clears the estimate. Closing the window discards pending taps. Choose **Apply** to set the initial tempo. Only a changed tempo adds a project undo step.

The CLI and MCP use `execute_action` with the same ID. Supply a window ID and an input timestamp from the same monotonic clock for each tap. [Automation](automation.md) covers the request, preview, script permissions and confirmation.

### Piano key maps

Right-click a piano key and choose **Edit key map…**. Select the track or a placed instrument instance. Enter a name, color or comment, or mark a **Keyswitch** to keep that key available outside the scale. The MIDI address stays between 0 and 127. Renaming leaves notes, velocity and pitch unchanged. **Restore default key** removes the entry in that scope. A track entry takes precedence for the entire key. Otherwise the first instance that maps the key in insert order supplies its entry.

Choose **Load key preset** for basic drums, string articulations or a saved preset. You can also paste JSON and choose **Import JSON**, or use **Copy JSON** to export the draft. Loading or importing replaces the draft for this scope. **Apply key map** writes the project. Named presets live in local `desktop.piano_key_presets` outside project undo history.

Use `query` on `tracks` to read `key_maps.track` or `key_maps.instances[instance]`. To replace a map with `set_key_map`, supply the current revision and track ID. Include an instance ID to target that instrument on the track. Use each MIDI number once. A name can have up to 64 characters and a comment up to 512. Colors are RGB triples from 0 to 255. Pass `{"keys":[]}` to clear the chosen scope. The example replaces the track map.

```json
{"op":"set_key_map","revision":42,"track":"keys","map":{"keys":[{"midi":24,"name":"Short","color":[139,191,244],"comment":"Low key","keyswitch":true}]}}
```

In project text, write `key 24 name "Short" color #8BBFF4 comment "Low key" keyswitch` inside a track or `instrument_key synth 24 name "Short" keyswitch` at the top level. Instance maps follow moves, copy independently and disappear on deletion or replacement. [Trusted scripts](automation.md) can call `tx.set_key_map("keys", mapping, instance="synth")` in a transaction. Reads require `project.read` and writes require `project.write`. To access an instance, also grant `plugins.read` for reads or `plugins.write` for writes. [Adapters](adapters.md) can supply mapping data.

Use `midi_channel` to set the track default. An instrument part can override it for [note expression](note-expression.md). Bind a private shared curve to a note occurrence in **Curves → Shared curves → + Target**. Use its `note_id` when calling `sample_curve`. A `tracks` query reports `midi_channel` as `null` when the track uses automatic assignment.

### Track parameters and automation

Select a track and open **Mixer**. Expand its node to adjust gain and pan, manage effects or open **Sends and inserts**. Track headers still offer mute, solo, instrument and output controls.

**Open an automation lane.** Right-click track gain, pan, the corresponding readout or a supported plug-in parameter in Velto and choose **Create automation**. Arrangement reveals the lane under its track, reusing it if already open. Opening a lane adds no points and leaves the project revision and undo history unchanged. You can also choose a parameter with **+** in the [Arrangement track header](studio.md). If the value for a new plug-in lane is unavailable, open its parameter page and retry once values appear. Existing curve instances remain accessible by parameter address.

Velto finds existing instances by project beat. Uncovered spans stay local until the first effective edit. For a full-song lane with existing gain or pan points, Velto preserves the original point IDs where possible. For linear or hold interpolation, it sends `edit_automation` operations in a `transaction`. Edits that need a curve, such as a Bézier bend, use `edit_curves` and preserve the underlying track points.

**Return to your last adjustment.** Choose **Edit → Add automation for last adjusted parameter**. The menu shows the track, plug-in if applicable, and parameter. You can bind `velto.automate_last_parameter` in Settings. It has no default shortcut.

Only a successful base value change from a control on this desktop qualifies. Previews, canceled or rejected edits, unchanged values, automation recording and native editor readback leave the previous target intact. Switching workspaces or losing the connection clears it. For plug-ins, Velto checks the current instance and parameter list before opening the lane. Read-only access to a lane grants no permission to change the base value.

In the Mixer toolbar, check the selected track's name and ID, then choose **Gain curve** or **Pan curve** under **Automation** to jump to **Curves → Track points**. If Curves is disabled, enable it first. In a narrow Mixer, open **…** for these links and **Add bus**.

Call `query` with `{"entity":"parameters","filter":{"track":"keys"}}`. Each row lists a stable address, type, unit, range, base value and flags for writing and automation. `track:keys:gain` follows the track ID through renames and reordering. Use dB for `gain`, −1 (left) to 1 (right) for `pan`, and Booleans for `mute` and `solo`. Combine several `set_parameter` and `edit_automation` requests in one `transaction` for a single undo step. Writing the current value back to a parameter or an existing point preserves the original text, revision and redo history.

Call `query` with `{"entity":"automation","filter":{"address":"track:keys:gain"}}` to list points in beat order. Add a point with `beat` and `value`. Omit `point_id` to allocate one. Both IDs and beats must be unique within the address. Beats run from zero through the project end, inclusive. To update a point, supply `point_id` and the fields to change. To delete one, supply only the point ID alongside the address and operation. `linear` (default) interpolates to the next point and `hold` keeps the current value. Before the first point the base value applies. After the last point its value holds.

For a read, call `get_parameter` with `{"address":"track:keys:gain","beat":2}`. To record, pass `record_at` explicitly to `set_parameter`. Writing at an existing beat updates the value and keeps the point ID and curve. Playback and audio export follow gain and pan on tracks and buses. A shared instance takes priority over the track points within its span. Writing a track point there leaves the shared source unchanged.

### Shared curves

A source stores a shape in local beats. Each instance places that shape in project beats and maps its values to a target. For example, add these lines before `finish` in a project with a `keys` track and at least eight beats.

```text
curve_source rise 2
curve_point rise a 0 0 linear
curve_point rise b 2 1 linear
curve_instance mod rise 2 6 midi:keys:1:cc:1 m1 20 110
curve_instance expr rise 2 6 midi:keys:1:cc:11 m2 45 125
curve_instance wet rise 2 6 mock:keys:reverb m3 30 10
```

For a placed [VST2, VST3 or CLAP device](plugin-host.md), choose **Plug-in parameter** in the curve editor and select the instance. Enter the zero-based parameter index for VST2 or the decimal parameter ID for VST3 or CLAP. For parameter 42 of instance `fx`, use `plugin:fx:vst2_42` for VST2, `plugin:fx:vst3_42` for VST3 or `plugin:fx:clap_42` for CLAP. Values range from 0 to 1. Use `edit_curves` and `sample_curve` even when the host is stopped. To find automatable IDs, use `query` on `parameters` with an approved host. A curve cannot launch a plug-in.

On macOS arm64, select an [Audio Unit](audio-units.md) in the same editor. Use `plugin:fx:auv2_42` or `plugin:fx:auv3_42` for decimal ID 42. IDs range from 0 to 4294967294 without leading zeros. The value is normalized to 0–1. The format must match the instance.

- **Source and point.** Give the source an ID and a positive length up to 131072 beats. Each point specifies source ID, point ID, local beat, value from 0 to 1 and outgoing shape. Start at beat zero and use distinct beats and IDs within the source. The last value holds. Use `linear`, `hold` or `bezier x1 y1 x2 y2`. Both handles use absolute source coordinates, with ordered beats inside the segment and values from 0 to 1. Optional `incoming y` sets the left limit and `step y` preserves a switch value at a cut.
- **Instance.** Supply instance ID, source ID, project start, positive duration, target address, transform ID and distinct native values for shape values 0 and 1. Each instance and each transform has its own project-wide ID. Up to 4096 instances fit in a project. Instances on the same target may touch. The later one owns the shared beat. The time map converts project beats to seconds.
- **Targets.** Use `track:keys:gain` (−90 to +12 dB) or `track:keys:pan` (−1 to 1). In `midi:keys:1:cc:11`, replace 1 with a channel from 1 to 16 and 11 with a controller number from 0 to 127. CC and `midi:keys:1:channel_pressure` take values from 0 to 127. CC64 holds each value until the next point. `midi:keys:1:pitch_bend` uses −8192 to 8191, centered at zero. `track:keys:velocity` uses values from 1 to 127 at note onset. The written velocity stays unchanged. MIDI endpoints must be integers. Samples round to the nearest integer, ties away from zero. `mock:keys:reverb` stores a percentage from 0 to 100 without loading a plugin.
- **Read.** Use `query` with `curve_sources`, `curve_instances` or `curve_points`. Filter instances by `target` or points by `source`. With `sample_curve`, pass `address` and project `beat`, or `note_id` instead of `beat` for velocity. At beat 5 the example yields 65, 85 and 20%. Outside an instance, mixer reads including `get_parameter` follow existing track points or the base value. Velocity falls back to the note. Other targets return `null`. Reading a curve never starts playback.
- **Playback and audio export.** The engine samples velocity once per note occurrence, including repeats. Arrangement notes use the track's MIDI channel, defaulting to 1. Live voices keep channels 1 to 16 separate. The built-in instrument uses CC1 for 5 Hz tremolo up to 50% depth, CC7 for volume, CC11 for expression and CC64 for sustain at 64 or above. Pitch bend shifts the pitch by up to two semitones in either direction. Channel pressure can double the gain. Sustain extends arrangement notes until pedal up or the project end, subject to the voice limit.
- **Timing.** Mixer automation follows project beats through tempo and meter changes. The engine interpolates prepared stereo gains between control points and compensates each strip's latency. MIDI controls update at mapped points and instance boundaries, with intermediate values on a project grid of about 4 ms. CC64 holds between points. At a shared boundary the new instance wins. After the last frame of an instance the underlying value returns. Very dense automation can exceed the plan budget of 2,000,000 preparation points. The engine reports this before using the new plan.
- **Recovery.** The engine restores the active notes, pedal and controller values at the current position when you seek, replace the plan or loop. It also restores them when a mix or stem starts partway through a passage. A stopped transport uses base faders for monitoring. Audio exports use their frozen project and exclude live overrides. Other CCs from 0 to 119 are available to the internal event consumer without a built-in sound mapping. You can edit CC120 through CC127 and mock targets, but they have no playback effect. Curves never send to hardware or load a plugin.
- **MIDI order.** Imported and recorded points use `hold`. At a shared beat the last message determines the value. To preserve every message on export, a point can end with `midi 5 before 2 0.5`. Here message 2 had normalized value 0.5 before message 5 set the point value. In JSON this is `midi: {"order":5,"before":[[2,0.5]]}`. Earlier messages count toward the point limit. The `before` pairs must have strictly increasing orders below `order`.

Send 1 to 128 ordered changes in `edit_curves`. For `add_source`, supply `source: {id,length,points}`. For `add_instance`, supply `instance: {id,source,start,length,target,transform:{id,from,to}}`. Use `update_instance` with `id` and any of `start`, `length`, `target`, `from`, `to`. Use `delete_instance` or `delete_source` with `id`. Detaching or removing the last instance keeps the source for reuse. To delete a source, first check `curve_instances` with `filter: {"source":"rise"}` and remove its references.

The example below changes one mapping, copies its source and draws on the copy. Pass the object as one entry in `preview_transaction.edits` with the current outer revision. Discard to cancel, or send the same batch to `transaction` to commit.

```json
{"op":"edit_curves","changes":[
  {"action":"update_instance","id":"expr","from":25,"to":95},
  {"action":"detach","id":"expr","source":"solo"},
  {"action":"replace_range","source":"solo","start":0.5,"end":1.5,
   "points":[{"id":"p","beat":0.5,"value":0.2,"curve":"bezier","handles":[[0.6,0.1],[1,1]]},
             {"id":"q","beat":1.25,"value":0.9,"curve":"hold"}]}
]}
```

Send a whole stroke as one sorted array. Begin at `start` and stay below `end`, except that the source end itself is writable. The engine splits crossing segments to preserve the shape outside the interval. A point defaults to `linear`. JSON uses `incoming` and `step_value` for boundary values. A shared edit affects every linked instance. With `project.read`, scripts can inspect `ctx.project.curves` and call `ctx.sample_curve(address, beat=5)` within the same 64-read budget as time conversions and event pages. With `project.write`, use `tx.edit_curves(changes)` in a transaction.

Use [instance chains](curve-links.md) for ordered, non-destructive stages, linked copies, project presets and baking. Append stages to a `curve_instance` line or save a named chain on its own `curve_preset` line. Read these with `query` on `curve_instances` and `curve_presets`.

Use `brush` to combine a stroke with the input. With `set_link`, two lanes can share time positions or normalized values. Use `bind_note` to follow the onset and length of a note occurrence by ID. In project text, `note OCCURRENCE_ID` replaces the start and length, and `link time DRIVER` or `link value DRIVER` goes before the stages.

### Find and open a plug-in

On Windows x64, use **Settings → Plug-ins** to check [search folders and scan results](plugin-discovery.md). Windows restores the saved catalog by default. Choose **Discover plug-ins** to build it or refresh it manually. For incremental checks, enable **Check for plug-in changes at startup** and choose **Save folders**. Choose an instrument from a track header or an effect from its Mixer strip. Only start plug-ins you trust. With factory bindings, double-click the occupied slot to open the [plug-in wrapper](plugin-wrapper.md). Check **Inspector → Plug-in devices** for the instance and see [host groups and diagnostics](plugin-host.md) if startup fails. The embedded editor uses native input and can briefly show a read-only texture during transitions. Choose **External** if capture or interaction fails.

### Share one instrument across tracks

Use [FL Studio Multi](fl-studio.md) or another compatible Windows x64 instrument in VST2, VST3 or CLAP format. Place it in the owner track's first slot. Use a separate MIDI track for each part. All part tracks, including the owner track for OUT 1, must be free of media clips and frozen clips. Inside the instrument, assign each part its own MIDI channel and output bus. Check the note input and outputs of the outer plug-in. Loading a project or editing the map grants no permission to run a plug-in.

Select the owner and open **Inspector → Plug-in devices → Instrument parts**. Check **Available outputs**. If the layout is unknown, start the instrument before adding secondary outputs. Use **Add part** or the three-part template, verify the draft, then choose **Apply parts**. Effects in each FL Mixer insert precede the return. Add a Velto insert to the receiving track for processing after the return.

Call `list_plugin_devices` to get the current `revision`, physical `devices` and logical `parts`. Replace one instance's list with `set_instrument_parts`. For example, with a device named `rack` on `keys` and an existing `bass` track, preview the following edits and use `transaction` with the same revision to commit.

```json
{"op":"preview_transaction","revision":42,"edits":[
  {"op":"set_instrument_parts","instance":"rack","parts":[
    {"id":"piano","instance":"rack","track":"keys","name":"FLEX","midi_channel":7,"output":1,"mixer_insert":5},
    {"id":"low","instance":"rack","track":"bass","name":"Sytrus","midi_channel":1,"output":3,"mixer_insert":8}
  ]}
]}
```

- Keep each part ID unique within the project (up to 123 bytes). Use each track once. Each instance allows up to 16 parts. Give each part a distinct MIDI channel from 1 to 16 and a distinct output number. Use only channels and outputs the instrument supports. The owner uses OUT 1. Other OUT numbers can skip buses and exceed 16. The optional `mixer_insert` field records a manual assignment from 1 to 500 in the nested mixer. Changing this number does not change the mixer itself.
- Output 3 uses auxiliary bus 2. The engine creates the `part_low` send on the owner at 0 dB. Adjust its level like any send. Use the parts list to change its destination or remove it. Keep the main output and separate returns free of duplicate audio. After changing the bus layout, start the affected group again. The verified desktop skips the Velto prompt.
- Omit a secondary part to detach it or supply `[]` to clear the map. The tracks, clips and shared device stay in the project. Detach the parts before replacing or deleting the owner. Each transaction shares one undo step. Only the physical device owns the plugin state and native editor.
- Node clients use `client.setInstrumentParts(revision, instance, parts)`. Trusted Python actions use `tx.set_instrument_parts(instance, parts)`. Reading `ctx.project.instrument_parts` requires `project.read` and `plugins.read`. Writing requires `project.write` and `plugins.write`. The operation edits routing only.

### Mapped VST3 parameters

Follow the [host adapter example](adapters.md) to register your range mapping and launch the engine with `--adapter-host store match.json sha256`. Start the matching VST3 instance, query `parameters` and look for `value_source` equal to `host_controller`. Pass the returned address, including the current generation, to `get_parameter` or `set_parameter`. Values use the units you declared. One changed batch for one instance adds one undo step. Query again after a host restart.

Opening a Windows VST3 editor does not grant access to its controls. To authorize reading one numeric field, use the [accessibility mapping](adapters.md) with `--adapter-access store match.json sha256`. The `editor_range` row is read-only. Scripts also need `windows.control`.

### Offline plugin parameters

Open **Inspector → Plug-in devices → Parameters** on a bound instance. You can also expand an unplaced bound state. Drag a number or type it, select an enum option, toggle a switch or edit text or curve points and choose **Apply**. Each changed gesture submits one revision-checked edit. A [custom panel](studio.md) can use the same controls on a placed device.

Plugin rows in both `query` and `get_parameter` include `step` in native units, measured from `min` or zero. A null step imposes no grid. Integer values default to a step of one. `declared_automatable` reports the provider's declaration. Use `automatable` for the current engine capability, which is false offline.

Follow the [adapter example](adapters.md) to launch the engine with `--adapter-fixture store match.json` on a project copy. This explicitly binds one simulated instance. Query `{"entity":"parameters","filter":{"instance_id":"fx"}}` and pass the returned address, such as `plugin:fx:mix`, to `get_parameter` or `set_parameter`. Unbound placeholders grant no access. No plugin code runs.

For a [user-written offline mapping](adapter-runtime.md), run the approved handler locally with `tools/adapters.py run`. Pass `--adapter-runtime store plan.json sha256` at engine startup. Only the named simulated instance can use the pinned routes. A writable parameter reports its write provider and source in `write_source`.

For the [simulated editor](adapter-runtime.md), request individual fields with `--window FIELD read` or `--window FIELD read-write` and approve `--allow windows.control` at mapping time. Append `--adapter-editor INSTANCE` to that mapping at launch. Query the current address before use. Its window key includes the editor generation.

Both track and plugin rows report descriptor `version`, `provider`, `source`, `type`, `unit`, `min`, `max`, `choices`, `readable`, `writable`, `automatable`, `realtime` and `undoable`. Use the current row to choose a value. A plugin transaction or preview accepts up to 128 `set_parameter` and `edit_plugin_parameter` edits for one instance. Submit other edits separately. For a drag, send the proposed changes to `preview_transaction` against the original revision and call `transaction` once on release. Each changed batch adds one [project history](plugin-history.md) entry.

### Editing the arrangement and routing audio

Read the current `get` result for IDs and the revision. Each clip has a track-local `id` and a project-wide `uid`. A cross-track move keeps the UID even if a name collision changes the local ID. For `edit_note` and `edit_clip`, pass the current track ID and either clip identifier.

**Move a window.** Drag the title area of any Velto window or dialog. Modal dialogs keep blocking the controls underneath. System file pickers and vendor editors handle their own controls.

**Reorder tracks.** Drag a track header in Arrangement to preview the new order of headers, clips and expanded automation lanes. Turn off **Settings → Appearance → Palette → Interface animations** for immediate track and panel previews. A click selects the track. Dragging keeps the current selection on its original tracks. Drop inside the track area to send one `transaction` with an `edit_track` update. For example, to move `keys` to the top, include `{"op":"edit_track","action":"update","track":"keys","position":0}` in `edits`. Supply the current `revision` on the transaction. One undo restores the order. Velto skips the update if you cancel, drop outside the track area, return to the original position or receive a new revision during the drag. A new revision invalidates the marquee.

- **Tracks.** For `action: add`, omit `track`. For `update`, `duplicate`, or `delete`, supply the existing track ID. You can set the name, sound, color, position and output when you create, update or duplicate a track. Redirect incoming connections before deleting a bus. Keep at least one track.
- **Clips.** Use `add` without `clip` for an empty clip, by default one bar at beat 0. Use `update` or `duplicate` with a clip ID. Set `start` in project beats and specify either `length` in beats or `bars` in whole bars. Copies default to the end of the original. A shorter length cuts off notes at the new end. For `delete`, supply just the track and clip IDs alongside the action and revision.
- **Split and trim.** Use `split` with `at` strictly inside the clip, measured from project beat 0. In 4/4, `at: 6` cuts at bar 2 beat 3. Alternatively, give the left length in `length` or `bars`. For MIDI, use `trim` with project beats `start` and `end` to keep a nonempty interval inside the clip. Each part retains only the portion of each note inside it. A note ending at the cut stays on the left, one starting there stays on the right, and a sustained note becomes two notes. The left or trimmed placement keeps its UID and surviving occurrence IDs. The right placement gets a new UID and new occurrence IDs. Other placements keep their music.
- **Notes.** For `add`, supply `start` in beats and `midi` pitch. The defaults are one beat and velocity 96. For `update`, `duplicate`, or `delete`, supply one `note_id` or a nonempty array of distinct `note_ids`. Zero-based `index` and `indices` refer to the current order in `clip.notes` and can change after an edit. Batch updates and copies apply the first selected note's changes to the others as offsets. For `quantize`, supply a positive `grid` in beats. Omit the selector to quantize the entire target.
- **Split clips at playhead** (`velto.split_clip`). Select a clip or drag across several tracks, then choose **Edit → Split clips at playhead**. Velto splits only selected MIDI and media clips that cross the playhead. Clients can group one `edit_clip` with `action: "split"` and the same `at` per placement in a single `transaction`.
- **Split notes** (`velto.split_notes`). Select notes in the piano roll and choose **Edit → Split notes**. Drag a time selection in the piano roll or across tracks to cut at both boundaries. Without a time selection, each grid line inside a selected note makes a cut, measured from the clip start. With the grid off, a time selection is required. The first piece keeps its occurrence ID. Later pieces get new IDs. All pieces retain pitch and velocity.
- **Automate note splits.** In `edit_note`, use `action: "split"` with an explicit selection in instance scope. Supply either `"range":{"start":1.5,"end":2}` in project beats or a positive `grid` in beats. For the first note of the example project, include `{"op":"edit_note","action":"split","track":"keys","clip":"keys:Ripple","note_ids":["keys:Ripple:n3e_0"],"grid":0.25}` in `transaction.edits`. Use IDs from `get` or `query` and put the revision on the transaction. Both split commands submit all target placements together. Cuts on existing edges do nothing. One undo restores a changed batch, and a failed batch changes nothing.
- **Instance edits.** With the default `scope: "instance"`, use the displayed note's `id`, pitch, and clip-relative position. Repetitions have distinct IDs. Editing a shared, repeated, or transposed clip creates a private pattern for that clip. The occurrence IDs stay the same, while `source_id` points to the new pattern.
- **Pattern edits.** Set `scope` to `"pattern"` to edit all references and repetitions. Supply either the displayed note's `id` or its `source_id` in `note_id`. Positions are relative to the source pattern and pitches precede transposition. An invalid pitch in any placement rejects the whole edit.

**Select across tracks.** For `query` on notes or clips, use a filter such as `{"tracks":["keys","pad"],"range":{"start":1.5,"end":3.25}}`. Add `clip_uids` to filter several placements by UID. The half-open interval includes objects that overlap it, including notes already sounding at the start. Note rows include `project_start` in project beats and `start` in clip beats.

Pass the same object as `selection` to `get_context` or `execute_action`. Limit placements with `clip_uids`. Omit `note_ids` to select all overlapping notes in the range, or provide distinct occurrence IDs for an exact subset. An empty array selects no notes. IDs alone can span the project. Unknown IDs, duplicates, and occurrences outside the requested scope fail the request. With `tracks` or `clip_uids`, singular `track` and `clip` describe focus only. Otherwise they restrict the selection. An explicit selection never inherits desktop focus. The snapshot lists notes in track, clip and note order. Send one `transaction` with each note's track, clip UID and occurrence ID to edit the selection in a single undo step.

The engine derives missing IDs when loading text. Keep any explicit `uid` and `id` annotations during manual edits. For example, `note 1:1 A4 1 80 id lead` pins the local key `lead`. Each source event in a pattern needs a distinct key. For chords and step sequences Velto derives a key for each generated note. API edits preserve note IDs when moving, repitching, or changing velocity. Direct text edits can change inferred IDs. Always read current IDs from the engine.

**Move the playhead.** With the default mouse bindings, clicking either the section row or the bar numbers in Arrangement sends a `seek` on every release, even during playback or repeated clicks. Drag the triangle at the top of the ruler to preview a position. Hold it near either edge to scroll when zoomed in. Release to send one `seek` within the song, or cancel to restore the view. The loop and selection stay intact.

**Loop range.** Click **Loop** to toggle playback looping. Right-click the same control, including in **More controls**, to edit **From** and **To** in project beats. **Use clip** takes the focused clip's bounds when available. **Entire song** restores the full range. Drag across either ruler row to draw a range without seeking. If both ends snap to the same beat, the range stays unchanged. Drag either end of the colored band below the ruler to resize the range, or drag the middle to move it without changing its length. By default, double-clicking the band resets the range to the entire song. The ruler menu also offers **Reset loop range** (`velto.reset_loop_range`). Both resets send `set_transport` with `{"loop_start":0,"loop_end":0}`. The end follows the project length. Setting bounds leaves the loop switch, selection and project history unchanged.

**Track switches.** M and S are mutually exclusive on each track in Arrangement and Mixer. Multiple tracks can solo together. You can customize the two active button colors separately in the theme settings. Choose **Clear M/S** beside the track count or invoke `velto.clear_mute_solo` to turn both switches off on all tracks and buses, including those off screen. This requires global edit access. One undo restores the previous switches. If all are already off, nothing is written.

**Deselect clip.** Right-click the Arrangement ruler and choose **Deselect clip** to clear a current marquee or release a focused clip while keeping its track selected. A marquee alone clears locally. To release a focused clip via the API, call `select` with just its `track`. The band below the ruler shows the loop range. It survives deselection, and by itself leaves **Deselect clip** disabled. See [ruler bindings](keymaps.md).

**Select in Arrangement.** With **Select**, drag from any blank part of the grid, including a margin or corner, to draw a marquee in either direction. Its edges do not snap. Moving and resizing clips still respect snapping.

A single click on blank space clears the clip selection and marquee. The row determines which track to select and the horizontal position determines where to seek. In the time margin beside a track, the click selects that track without seeking. Above or below the tracks, a click within the song only seeks. In a corner outside both, it only clears the selection.

In the piano roll, **Select all notes** and a marquee keep each selected note highlighted. Hover alone gives no selection mark. Right-click and choose **Deselect notes** to keep the clip open and the playhead in place. With the FL Studio preset, clicking empty space first clears any selected notes. A separate click with no selection adds a note.

Try this on the example copy. It adds a bus, routes `keys` to it, enables the metronome, and loops from bar 2 up to the start of bar 4.

```powershell
$session = (& $velto get | ConvertFrom-Json).result
if ($session.document.error) { throw $session.document.error }
$bus = @{ revision = $session.revision; action = 'add'; name = 'Bus' } |
    ConvertTo-Json -Compress | & $velto edit_track - | ConvertFrom-Json
if (-not $bus.ok) { throw $bus.error }
@{ revision = $bus.result.revision; action = 'update'; track = 'keys'; output = $bus.result.status.track } |
    ConvertTo-Json -Compress | & $velto edit_track -
'{"metronome":true,"loop_start":4,"loop_end":12,"master_gain":-3}' | & $velto set_transport -
'{"enabled":true}' | & $velto loop -
```

**Mute and solo.** Enabling one clears the other on the same track in a single edit. Turning one off never enables the other. Active track group links copy the requested switch value to linked members. Tracks outside the group keep their solo states. A single `set_track` that requests both as true fails with `invalid`. Separate edits in a transaction take effect in order. If older source enables both, mute takes priority until a switch changes. Undo restores the original text.

Muting a bus closes paths through that bus. A parallel direct output stays open. Soloing a bus includes its inputs and excludes their parallel dry paths. Soloing a source keeps its downstream paths open and excludes sibling sources. A sidechain feeds a separate input and never sums into the destination's main signal.

### Sends, sidechains and insert order

**Mixer canvas.** Drag a track, bus or Master by its title to move it on the [Mixer canvas](mixer-network.md). Positions and collapsed nodes are saved per project in `desktop.mixer_layouts`. Moving a node leaves Arrangement order, routing and project history unchanged. Drag the main output to reroute a track, or drag **+** to add a send or sidechain while keeping the main output. Use **Chains** to edit a network's internal connections.

On the **Mixer** toolbar, choose **Add bus** to create a regular track. In a narrow panel, look under **…**. On the source track's node, open the **Sends and inserts** dialog. Choose the bus under **Add send**. Set the send to **Pre-fader** to keep it independent of source gain and pan. For a sidechain, add an insert on the destination first, then choose that insert from the source's send menu. **Earlier** and **Later** move the slot without changing its incoming connections.

Preview these edits together on the example project. The first send goes to the main input of `pad`. The second supplies a separate sidechain. Replace `revision` with the current value and use `transaction` to commit.

```json
{"op":"preview_transaction","revision":1,"edits":[
  {"op":"edit_routing","track":"pad","kind":"insert","action":"add","id":"input","latency_frames":64},
  {"op":"edit_routing","track":"keys","kind":"send","action":"add","id":"room","target":"pad","tap":"pre","gain_db":-9},
  {"op":"edit_routing","track":"kick","kind":"send","action":"add","id":"key","target":"pad:input"}
]}
```

- **Identity and edits.** IDs are unique per track and kind. Omit `id` on `add` to allocate one. For `update`, pass the ID and changed fields. For `delete`, pass the ID alone with the track and kind. Disconnect incoming routes before removing a target. Edits require `project.write` in scripts.
- **Send levels.** Use a track ID or `track:insert[:bus]` for `target`. Defaults are `post` and 0 dB. Adjust −90 to +12 dB with `gain_db` or use `set_parameter` at `send:keys:room:gain`. Discover and read this base value through `query` and `get_parameter`. Send gain does not accept `record_at`.
- **Plug-in buses.** VST2, VST3, CLAP and Audio Units use bus 0 for the main path. In project text, write auxiliary bus numbers and instrument OUT numbers as decimal integers from 1 to 4294967295 without signs or leading zeros. This range describes the syntax. The [host](plugin-host.md) checks the actual layout and resources at launch. An empty insert accepts only sidechain 1. An auxiliary output requires a placed device. Offline wiring loads no plug-in.
- **Select a bus.** `send key pre bus:input 0` feeds sidechain 1. Set `target` to `bus:input:2` for sidechain 2. Choose **Auxiliary output** or set `tap` to `insert:bus`. For example, `send snare drums:31 room -6` taps auxiliary output 31 of insert `drums` before later inserts and the fader, sending it to `room` at −6 dB. No intermediate sends are needed. Check `input_bus` and `output_bus` on the corresponding graph edges. Script writes to plug-in sidechains, auxiliary sends and their levels require `project.write` and `plugins.write`. Start the affected group again after changing the set of connected buses.
- **Alignment.** Insert `position` is zero-based and defaults to the end. Each slot reserves 0 to 16,384 frames, default 0. At each bus, sidechain join and master sum, the engine delays shorter branches to align them with the latest input. Inspect `get_context` with `fields:["graph"]` for order, active edges, delays and total latency in frames. Scripts need `graph.read` for this plan.
- **Parallel scheduling.** Request `get_context` with `fields:["graph"]`. Each array in `graph.channel_levels` lists channel node IDs that can run independently. For example, two tracks feeding a bus can share the first level. The bus follows both, even if one feeds only its sidechain. The engine chooses how much work to run in parallel. `graph.order` retains the stable order used to sum inputs. Reading the plan changes neither the project nor its history.
- **Limits.** Each track allows 16 sends and 16 inserts, with 2,048 combined per project. Paths can span 65,536 frames and the graph can reserve 2,097,152 stereo frames for delays. Missing targets, cycles including sidechains, and out-of-range edits fail before saving.

### Media references and clips

In [Media.veltopack](../examples/Media.veltopack), `media voice "Media/voice.wav" 12` declares a 12-second source. Inside a track, `media_clip intro 2:1 voice 1.5 3` places seconds [1.5, 4.5) at bar 2. The optional source duration bounds every use. Each reference has a project-local ID. Placements follow the same clip ID and optional `uid` rules as MIDI clips. A project allows 4,096 references and 20,000 clips. Editing placements leaves the original untouched.

In **Browser → Media**, choose a WAV or AIFF in an authorized folder. **Add at playhead** imports a copy and places it on the selected track in one undo step. The following direct request starts at beat 4 on `keys` and trims the end if necessary. Use the actual revision and an unused source ID.

```json
{"op":"edit_media","revision":7,"action":"add","id":"voice","path":"takes/voice.wav","placement":{"track":"keys","start":4}}
```

- **Time.** Start positions, split points and trim ranges use project beats. Media offsets default to zero. Add, update and duplicate accept a positive `duration_seconds` or a beat length or bar count. When adding a clip for an existing reference, `edit_clip` defaults to the declared source duration minus the offset. If the duration is unknown, the clip spans one bar in the starting meter or stops at the project end, whichever comes first. The `edit_media` import above uses the file duration, capped by any declared duration and the project end. A move or time map edit preserves source seconds and recalculates the beat span. Trim and split use elapsed time through ramps and meter changes. Regions must fit the project and any declared source bound.
- **Paths.** For a direct `edit_media` add or relink, use a local absolute path or one relative to the outer package. External imports require read access. The engine verifies the content and prepares a copy. Direct sessions save all pending package edits with it. In managed sessions, explicitly commit your draft to publish it. `Media/` is reserved for known package members. Transactions, proposals and Source edits can refer to existing members. They cannot import external files.
- **Recovery.** Use **Check files** or `check_media` to refresh `available`, `missing`, `not_file` or `inaccessible` without changing history. Availability means a regular file exists. Select a reference and change its path with **Relink all uses** or `edit_media` with `action: "relink"`. This preserves every placement and the declared bound unless supplied again. Check the new path explicitly. Undo restores the previous path. Only unused references accept `delete`.
- **Automation.** Query `media` for references and `clips` with `filter.media_id` for placements. Each media clip carries `media.source`, `media.offset_seconds` and `media.duration_seconds`. Scripts read `ctx.project.media` with `project.read` and use `project.write` for edits. Invoke `velto.check_media` separately with `media.read`, `project.read` and `actions.invoke`. The completed job contains `media.items`. File checks cannot run in previews or transactions.

### Preparing media for playback and export

1. For external files, specify dedicated read-only source folders with `--media-dir` or the launcher's `-MediaDir`. Only grant the files and capabilities you intend to share. Drive roots, links and parent traversal are excluded. Embedded recordings and freezes need no external grant.
2. A direct external import prepares the copy automatically. For a subsequent load, query `media` and copy its current `path` exactly. For example, in the factory Media package, use `{"revision":7,"id":"voice","action":"load","path":"Media/voice.wav"}` in **Actions → prepare_media**, substituting the latest revision. An imported file receives a new `Media/import_…` name. A successful load sets `prepared` to true. Include the returned `fingerprint` on a later load to require the same content.
3. Play or export the arrangement. All placements of that ID share the loaded snapshot. The engine applies each placement's cuts, direction, gain and fades before the track inserts and fader. Overlapping clips add together, including both edges of a crossfade. Shared clip curves override the corresponding local settings within their active range.

- **Files.** Use mono or stereo WAV or AIFF with 8, 16, 24 or 32-bit integer PCM, or 32-bit float WAV. Rates must be whole numbers from 1 to 768000 Hz. Declared frames and rate must match. A declared duration cannot exceed the file. [Project packages](project-packages.md) allow up to 256 MiB per file and 1 GiB in total for embedded and linked media combined. Direct import and collection keep the 256 MiB per-file limit.
- **Storage.** Allow time and temporary disk space for a full copy and verification. Loading an existing reference over 16 MiB with `prepare_media` uses a temporary file. Smaller loads can also use one if decoding them would put the resident stereo frames over 512 MiB. Temporary snapshots share a limit of 8 GiB and 256 files. Both budgets include snapshots held by export jobs. Unload unused sources to free space. Failed or cancelled exports keep their snapshots while you can retry them.
- **Long arrangements.** Velto counts overlapping placements separately. Above 256 MiB of scheduled stereo frames, a background worker prepares a sliding window. A seek starts a fresh window if the new plan still needs streaming. If a page misses its deadline, playback stops and `status.audio_error` explains why. Offline export waits for pages and fails on a read error.
- **Lifetime.** When you load a source, Velto creates a session snapshot and rechecks the original file's fingerprint. A failed reload leaves the previous snapshot intact. Disk changes and client disconnects do not refresh it. On reload, Velto also checks the package or link fingerprint. To use changed content, import the replacement with `edit_media`. Use `action:"unload"` with only the ID and revision to release it. Changing the reference path or bounds, deleting it, switching projects or restarting also releases the session copy. These load and unload operations leave project history unchanged.
- **Offline clips.** Playback skips unavailable or out-of-bounds placements and reports the first problem in `status.audio_error`. Exports require every source used by the requested range and routing. A missing source rejects the batch before any job starts. Accepted jobs and retries retain the original source data even after an unload, file change or project switch.
- **Processing support.** Native media supports [independent pitch, time stretch and Warp](media-stretch.md). A `clips` query returns `unsupported_processing: []` for valid media and `null` for MIDI. Check `prepared` separately in the `media` query. ARA bindings retain their timing and automation limits even while bypassed. Enabled bindings require the matching approved endpoint.
- **Scripts.** Invoke `velto.prepare_media` separately with `actions.invoke`, `project.read`, `media.read` and `files.read`. Read `media` on the completed job. Previews and transactions cannot load or unload files. Checking availability, opening projects and restoring layouts never grants read access.

### Reading a waveform

For a managed desktop, waveform access requires the global `files` capability. Losing it clears the cached peaks and sets `media_generation` to `null`. Narrow clips show a line while waiting and a cross when unavailable. Zooming and scrolling request peaks only within the visible part of each clip. The desktop draws signed peaks on a fixed logarithmic scale for both ordinary and frozen clips. The display transform preserves silence and never changes the linear peak values returned by the API.

After **Prepare**, Arrangement shows each visible clip's source peaks before gain, fades and effects. The display follows the tempo map, trim, offset, reverse, stretch and Warp anchors even when a processor is unavailable. Each prepared source has a shared peak index. Queries may read partial blocks from the verified temporary copy. They never reopen the original or change the project or history.

1. Query `clips` for the placement UID and bounds. For the example above, if `keys:intro` covers beats 4 through 6, call `read_media_peaks` with `{"revision":7,"clip_uid":"keys:intro","start":4,"end":6,"columns":1500}` using the current revision. The half-open range must lie inside the clip. Divide it into 1 to 65,536 equal columns in project beats.
2. The reply includes `revision`, `media_generation`, `clip_uid`, source `id`, `prepared`, `start`, `end`, `columns`, `offset`, `next_offset` and `peaks`. Each pair is the signed `[min,max]` across both channels in project order. At high zoom several columns can share a frame. An unloaded source returns `prepared:false`, an empty array and no next page. A placement outside the loaded source is invalid.
3. Start at `offset` 0. Choose 1 to 1,024 columns per page with `limit`. The default is 1,024. Repeat the same range and column count with the returned `next_offset` until it is null. Pass the first page's `media_generation` on subsequent calls. Compare it with `get` or `sync` to detect loads and unloads without a revision change. On `conflict`, refresh both values and start over. Discard pages on disconnect.

Trusted Python scripts can call `ctx.read_media_peaks(clip_uid, start, end, columns, offset=0, limit=1024, media_generation=None)` with `project.read`, `media.read` and `files.read`. Queuing `velto.read_media_peaks` separately as an action also requires `actions.invoke`. Read the page under `media` on the completed job.

### Non-destructive media edits

Use **Actions** or the API to edit a placement without opening the original file. Use the current track and the stable clip UID even after a move. Preview these edits with `preview_transaction` and submit them with `transaction` at the same revision. The example assumes a `keys:intro` placement at least one second long with room in the source for a new offset.

```json
[
  {"op":"edit_clip","action":"slip","track":"keys","clip":"keys:intro","offset_seconds":0.5},
  {"op":"edit_clip","action":"update","track":"keys","clip":"keys:intro","gain_db":-3,"reverse":true,"fade_in_seconds":0.1,"fade_in_shape":"equal_power","envelope":[{"id":"a","seconds":0,"gain_db":-12},{"id":"b","seconds":1,"gain_db":-3,"curve":"hold"}]}
]
```

- **Bounds.** To declare an exact frame count, write `media voice "Media/voice.wav" frames 576000 48000` or give `edit_media` both `frames` and `sample_rate` (frames per second) instead of `duration_seconds`. Use `offset_frames` or `duration_frames` in place of the corresponding seconds. `query` on `clips` returns `source_frames` as a half-open range with `start` and `end`, or null without frame metadata. Each absolute endpoint rounds to the nearest frame. Empty or out-of-bounds intervals fail.
- **Edges.** `trim` takes overlapping project beats [start, end). You can extend either edge again after reopening, up to the source and project bounds. `slip` sets the absolute source offset without moving or resizing the clip. `reverse` changes which edge maps to the start of the source interval. The left piece keeps the UID on split. Both pieces and duplicates have independent settings and envelope points, and share the original source ID. New cut edges start without a fade.
- **Fades.** On add, update or duplicate, use nonnegative `fade_in_seconds` and `fade_out_seconds`. Each edge has a `fade_in_shape` or `fade_out_shape` of `linear` (default), `equal_power` or `s_curve`. To match both fades, use `action:"crossfade"` with the left `clip`, the right `other_clip` and optional `shape` (default `equal_power`). The two clips must partially overlap on the same track. The operation sets both edges to the elapsed overlap in seconds in one undo step. Later edits to either edge are independent.
- **Gain.** Set `gain_db` from −90 to +12 dB (default 0). Supply `envelope` as an array of points with distinct IDs, increasing local seconds and gain in dB. Use `linear` or `hold` for the outgoing segment. An empty array clears the envelope. Project text uses options such as `gain_db -3 reverse true envelope a:0:-12:linear,b:1:-3:hold` after the duration. Options starting with `x_` retain a single unquoted value. Trimming shifts local times and retains hidden points. Their `beat` is null in `query` on `automation`.
- **Addresses.** Filter `parameters` by `{"clip":"keys:intro"}`. Use `get_parameter` and `set_parameter` with `clip:keys:intro:gain_db` or another returned address. On gain, `record_at` and `edit_automation` take project beats including the clip end. The base value applies before the first local point. A shared `edit_curves` instance takes precedence in its active range. Gain and fade lengths use native values. Shape indices 0, 1 and 2 follow the order above. Reverse uses 0 or 1. These discrete targets hold each value. Offset, duration and the envelope array are base edits only.
- **Trusted Python.** Read `ctx.get_parameter(address, beat=4).value` with `project.read`. Inside `with ctx.transaction() as tx:`, use `tx.edit_clip("keys", "slip", clip="keys:intro", offset_seconds=0.5)`, `tx.edit_media` or `tx.set_parameter` with `project.write`. Editing the project requires no permission to inspect files. The [events](events.md) distinguish reference changes from placement changes.

### Pitch, stretch and warp

This example stretches a three-second placement to 4.5 seconds and lowers its pitch by three semitones. The second edit places the source landmark at 2 seconds. The last edit moves it to 2.25 seconds after the clip starts. Use one `transaction` to commit these changes to the project metadata in one undo step. Prepare the source to hear the changes in native playback or export.

```json
[
  {"op":"edit_clip","action":"update","track":"keys","clip":"keys:intro","pitch_semitones":-3,"stretch_ratio":1.5},
  {"op":"edit_clip","action":"update","track":"keys","clip":"keys:intro","warp_edit":{"action":"add","id":"hit","seconds":2,"source_seconds":1.5}},
  {"op":"edit_clip","action":"update","track":"keys","clip":"keys:intro","warp_edit":{"action":"update","id":"hit","seconds":2.25}}
]
```

- **Pitch and duration.** Media add, update and duplicate accept fractional `pitch_semitones` (−48 to +48, default 0) without changing duration. `stretch_ratio` (1/16 to 16, default 1) preserves pitch. Multiply the native `duration_seconds` by the ratio for the `output_seconds` returned by a clips query. `length` or `bars` sets the output span and the engine divides its elapsed seconds by the ratio to find the source duration. Use only one duration unit. `transpose` applies to MIDI.
- **Coordinates.** Each `warp` point has a clip-local `id`, output `seconds` and `source_seconds` travelled from the playback start. Both distances increase even in reverse. New points belong strictly between the implicit start and end. The engine interpolates linearly and checks each segment against the same stretch limits. In project text write `pitch_semitones -3 stretch_ratio 1.5 warp hit:2.25:1.5,tail:3.5:2`. A ratio change scales existing warp times. Fades and gain points keep their output seconds.
- **Editing.** Replace the ordered `warp` array or clear it with `[]`. On update only, `warp_edit` takes one ID and an action. Add requires both coordinates, update takes either or both, and delete takes only the ID. An absolute project `beat` can replace `seconds`. An absolute `source_frame` can replace `source_seconds` on a source with declared frames. Use one unit per axis. The edit uses the resulting start, offset, direction and stretch. Conflicting fields, duplicate IDs or crossing coordinates reject the batch.
- **Cuts.** Trim and split use the mapped source boundaries and recompute the ratio for each visible interval. Each piece retains the original IDs, including points outside its window. If a cut would lose a segment's slope, the engine saves the former boundary as an extra point with a fresh ID such as `warp_edge1`. Pulling the edge back restores the map. Beyond the last point the edge slope continues up to the source or project bound. A slip changes the offset, leaving the local map intact. Copies and templates retain these settings.
- **Reading and automation.** Use `clip:<uid>:pitch_semitones`, `clip:<uid>:stretch_ratio` and `clip:<uid>:warp` with `get_parameter` or `set_parameter`. Pitch also accepts shared curves in semitones. Stretch and warp define placement timing and accept base edits only. In Python, use `tx.edit_clip("keys", "update", clip="keys:intro", stretch_ratio=1.5)` with `project.write`.

Use `media_clip … muted true` to mute a placement without removing its source or ARA references. A [track version](track-versions.md) is declared with `track_version id active|inactive "name" [selected clip_id]`. Only an inactive version can specify `selected clip_id`. Append `version id` to a `clip` or `media_clip` in an inactive version. Frozen rows take no version suffix.
- **Conversion.** With `project.read`, `ctx.convert_time(clip="keys:intro", local_seconds=2.25)` uses the same `convert_time` request as other clients. Supply a UID and one project position, `local_seconds`, absolute `source_seconds` or absolute `source_frame`. Both edges are valid. Here `source_seconds` measures from the beginning of the file. The response includes these coordinates and `source_sample_rate`. The two source frame fields are null without declared frames. The request's `sample_rate` controls project frames only.

### Previewing and committing a batch

Put the current `revision` on the outer request. Each entry in `edits` supplies `op` and its arguments without a revision. For arrangement edits, you can combine `edit_note`, `edit_clip`, `edit_track`, `edit_track_version`, `edit_mix_snapshot`, `edit_modulation`, `edit_vca`, `edit_routing`, `edit_media`, `edit_time_map`, `persist_project_id`, `set_track`, `set_key_map`, `set_midi_chain`, `set_instrument_parts`, `set_parameter`, `edit_automation`, `edit_curves` and `set_tempo`. Use a separate batch for [one plugin's parameters](adapters.md), a single `edit_plugin_device`, a single `edit_network` or a single macro operation (`edit_parameter_macro` or `set_parameter` on a macro). The engine stages entries in order. Any invalid edit or revision conflict leaves the file and history unchanged. An unchanged batch adds no history entry.

On the example copy, preview a velocity edit and a pan adjustment together.

```powershell
$snapshot = (& $velto get | ConvertFrom-Json).result
$track = $snapshot.document.project.tracks[0]
$clip = $track.clips[0]
$batch = @{
    revision = $snapshot.revision
    edits = @(
        @{ op = 'edit_note'; action = 'update'; track = $track.id; clip = $clip.uid; note_id = $clip.notes[0].id; velocity = 101 }
        @{ op = 'set_track'; track = $track.id; pan = 0.2 }
    )
} | ConvertTo-Json -Compress -Depth 8
$preview = $batch | & $velto preview_transaction - | ConvertFrom-Json
if (-not $preview.ok) { throw $preview.error }
$preview.result.source
```

To accept the preview, send the same request with `$batch | & $velto transaction -`. Both responses include `revision`, `preview`, `changed`, `count`, and `status`. Preview reports the current revision. Committing changed text advances it once. If the file changes between calls, fetch a new snapshot before retrying. To label the step, add a string `name` to the outer `transaction` request, for example `"name":"Balance the keys phrase"`.

A request accepts 1 to 8,192 edits. Group consecutive ID-based updates by clip and scope so the engine can apply them in one pass. Staging is limited to 128 passes, 64 MiB of cumulative source text, and two million expanded notes across passes.

### Playing live notes

Use `source: "velto.audition"` for live previews that must stay out of MIDI takes on the same connection. The piano roll uses this source for key presses and optional note edit previews. Release each preview with the original source, window and trigger ID.

Keep one WebSocket open at `/v1`. Send each line as a separate text message. You can play while stopped. Live notes follow the track instrument, mute, solo, routing, pan, gain and master gain. Outside a [saved take](midi-recording.md), they leave the playhead, selection, project revision and undo history unchanged and stay out of MIDI and audio exports.

```jsonl
{"op":"midi_input","action":"note_on","source":"keyboard","window":"main","trigger_id":"press-1","target":"selected_track","note":60,"velocity":100,"channel":1}
{"op":"midi_input","action":"note_off","source":"keyboard","window":"main","trigger_id":"press-1"}
{"op":"midi_input","action":"sustain","source":"keyboard","window":"main","trigger_id":"pedal","targets":["keys","pad"],"channel":1}
{"op":"midi_input","action":"chord","source":"keyboard","window":"main","trigger_id":"press-2","targets":["keys","pad"],"notes":[60,64,67],"velocity":95,"channel":1}
{"op":"midi_input","action":"note_off","source":"keyboard","window":"main","trigger_id":"press-2"}
{"op":"midi_input","action":"note_off","source":"keyboard","window":"main","trigger_id":"pedal"}
{"op":"midi_input","action":"panic","source":"keyboard","window":"main"}
```

For each press, send `source`, `window`, a fresh `trigger_id`, a `channel` from 1 to 16 and either `target` or a nonempty `targets` array. Use track IDs, `selected_track` or connected [MIDI output IDs](midi-ports.md). The engine resolves the selection once. An unknown track or duplicate destination rejects the entire message. The reply includes the resolved destination or list, trigger ID, channel, message parameters and `repeated`.

| Action | Additional fields and effect on live input |
| --- | --- |
| `note_on`, `chord` | For `note_on`, supply `note`. For `chord`, supply a nonempty `notes` array of distinct integers. Pitches range from 0 to 127. Both actions require `velocity` from 1 to 127. One trigger releases all pitches on all original tracks. |
| `cc` | Set `controller` to `value`. Both range from 0 to 127. To change the setting on release, supply `release_value` from 0 to 127. Otherwise the setting persists. The built-in instrument uses CC1 for tremolo, CC7 for volume, CC11 for expression and CC64 for sustain (on at 64 or above). Other CCs retain their values without a sound mapping. |
| `program_change` | Set `program` to a value from 0 to 127 for subsequent live notes. Programs 0 through 4 select sine, triangle, saw, square and noise in order. Higher programs use the track sound. |
| `pitch_bend` | Set signed `value` from −8192 to 8191, centered at 0, with a range of two semitones each way. Release returns to center. |
| `aftertouch` | Set channel pressure with a `value` from 0 to 127. Higher pressure increases gain. Release returns to zero. |
| `sustain` | Hold the pedal. Released notes continue until the pedal lifts. In the example above the chord ends when you release `pedal`. |

- Controls affect only live voices on the same connection, source, window, track and channel. During playback, live CC1, CC7, CC11, pitch bend and pressure override the corresponding curve for those voices. The latest active hold wins. Releasing bend or pressure restores the previous hold or the current curve. A latched CC or an explicit release value stays in force until replaced or cleared by panic or disconnect. Live sustain and velocity belong to the live performance. Monitoring alone never writes automation. Control messages alone do not open an audio device.
- Release any hold with `note_off` and just its original `source`, `window` and `trigger_id` on the same connection. These IDs accept nonblank strings up to 128 UTF-8 bytes without control characters. Repeating a held ID returns the original press. The release reply counts released pitches or controls across targets in `released`, even when sustain defers the sound ending. Releasing again returns zero.
- On focus loss or window close, send `panic` for that window. Omit `window` to clear all windows of that source on this connection. Panic and disconnect clear affected notes, pedals and persistent controls. Changing projects clears live input. A reload keeps only destinations whose track IDs still exist.
- The engine accepts up to 64 live voices and 128 control entries across clients. Three notes on two tracks use six voices. A full pool or queue returns `busy` without applying part of the message. Releases have reserved space. If a client cannot send a release, close its dedicated connection. No `sync` call is required.

Use `list_actions` and `describe_action` to discover the corresponding `midi.*` actions. For example, call `midi.chord` through `execute_action` with the same arguments except `action`. The alias `midi.note` defaults to `note_on`. These session actions use `transport.write`. The MCP bridge keeps one MIDI connection per stdio session for direct `midi_input` and action calls. The CLI also accepts action IDs such as `velto-cli midi.cc`, but closes its connection after one reply. Use a persistent client for held input.

For an automatically released note, call `execute_action` with `id: "midi.play_note"` and `arguments: {"note":60,"duration_ms":250}`. The engine owns the timer after the CLI exits. Pass the returned `notes[0].schedule` to `midi.cancel` as `schedule` to cancel early. Read `get_context` with `fields: ["midi","keyboard"]` for engine time in microseconds and the specified or focused window's layer state.

Use `keyboard.create_layer` and `keyboard.bind` to save local shortcuts. Use `keyboard.activate_layer` with `arguments: {"layer":"piano"}` to switch one window temporarily. Specify `execute_action.window` to target a detached window. MCP also exposes [keyboard and mouse presets](keymaps.md) through `get_keymaps` and `set_keymap`. See [script permissions and scheduling](automation.md) for limits, errors and examples.

These built-in actions take no arguments. Assign them to shortcuts or custom buttons, use `execute_action`, or call `ctx.actions.invoke` in a trusted script with `actions.invoke` and the grants below.

- **Workspace.** `velto.toggle_arrangement`, `velto.toggle_piano`, `velto.toggle_mixer`, `velto.toggle_steps`, `velto.toggle_browser` and `velto.toggle_inspector` bring background tabs forward and hide visible panels, including detached windows. Disabled panels stay disabled. `velto.toggle_draw` switches between Draw and Select. `velto.toggle_snap` restores the previous snap mode when re-enabled. `velto.zoom_selection` fits the selected range, notes or clip. These actions require a desktop window and `ui.write`. `velto.deselect` clears the selection, keeping the clip open in Piano roll and releasing it in Arrangement. It also requires `transport.write`. None changes project history.
- **Project.** `velto.toggle_mute` and `velto.toggle_solo` toggle the selected tracks. For each linked group, the first selected member in project order determines the new value. `velto.octave_up` and `velto.octave_down` shift selected notes or MIDI clips by 12 semitones. An empty note selection leaves the clip untouched. Each batch takes one undo step and fails as a whole if any pitch would fall below 0 or above 127. Scripts need `selection.read` and `project.write`. Without a desktop, supply `revision` and `selection` on `execute_action`, for example `{"op":"execute_action","id":"velto.toggle_mute","revision":3,"selection":{"tracks":["keys","pad"]}}`.

### Copy, cut and paste MIDI notes

In the focused piano roll, use **Edit → Copy notes**, **Cut notes** or **Paste notes**. The studio keeps one in-memory note clipboard across its windows and project changes. Closing the studio clears it. These actions leave the system clipboard and script approvals untouched. Text fields keep their normal shortcuts. **Save a copy…** (`velto.copy`) still saves a project file.

Call `execute_action` with the piano roll focused. To specify the target yourself, provide the current `revision` and one MIDI placement in `selection.track` and `selection.clip` (ID or UID). For `note.copy` and `note.cut`, include 1 to 8,192 distinct occurrence IDs in `selection.note_ids`. A time range alone cannot cut notes. Only a successful request returns `result.clipboard`. Copy leaves the revision and history unchanged. After a cut, use the new revision.

Pass that object as `arguments.clipboard` to `note.paste`. Version 1 contains only `version` and `notes`. Each note has a nonnegative `offset` from the first onset and a positive `length`, both in beats. At least one offset must be zero. Each note also includes the displayed `midi` pitch from 0 to 127 and `velocity` from 1 to 127. The clipboard omits IDs, links and automation. This example places two notes in an existing clip. Replace the revision, track, clip and absolute project beat with your target.

```json
{"op":"execute_action","id":"note.paste","revision":3,"selection":{"track":"keys","clip":"Ripple"},"arguments":{"beat":2,"clipboard":{"version":1,"notes":[{"offset":0,"length":0.5,"midi":60,"velocity":96},{"offset":0.75,"length":0.25,"midi":67,"velocity":84}]}}}
```

The first onset uses `arguments.beat`, then the start of the time selection, then the playhead. Paste creates fresh occurrences alongside existing notes, including overlaps. The range sets the start only. Every note must fit in the clip. Cut and paste each commit one instance-scoped transaction and take one undo. Other placements keep their notes. Invalid data, a stale revision or a conflicting disk edit aborts the whole request. A failed cut preserves the previous desktop clipboard.

Trusted scripts invoke one clipboard action at a time, separately from previews and other edits. All three require `actions.invoke`, `selection.read` and `project.read`. Cut and paste also need `project.write`. Paste needs `transport.read` to fall back to the playhead. Copy and cut return `clipboard` on the completed job. Scripts and API clients exchange the data explicitly and cannot read or replace the studio's clipboard.

### Collect a portable project

The default `media_mode: "copy"` duplicates external files. **Symbolic links** (`symlink`) keeps those originals outside the package and requires continued access. In both modes, frozen audio, recordings, consolidated clips and directly imported files remain embedded, including retained versions. Check these files before sharing. See [Project packages](project-packages.md) for repair, copying and recovery.

1. Start the engine with `--media-dir` for each folder containing original files, including earlier versions you have relinked or removed. Save any Source draft. Choose **File → Collect project** and enter a new folder under an existing local directory. Relative paths start in the open project's directory. Drive roots are excluded.
2. Choose **Preview** to check the file list, destination names and total media bytes. Inspect unused and protected material before sharing. Velto copies each distinct source file once, numbers names to avoid collisions and keeps the original bytes. Collection accepts up to 4,096 WAV or AIFF files, 256 MiB each and 1 GiB in total. The separate resource copy limit is 256 MiB of distinct blobs. Missing files, unapproved locations, unmanaged links, parent traversal and damaged resources block collection.
3. Choose **Export portable folder** to export an archive directory. Keep `project.velto`, `Media/`, the resource index and any link manifest together. To create a project you can open, use **File → Save a copy…** and choose a new `.veltopack`.

The new project keeps placements, declared bounds, retained pattern, curve and media versions, protection flags and referenced plug-in component and controller state. Media version keys reflect the new relative paths. Take markers follow the corresponding versions. Plug-in binaries, files referenced inside opaque state, unrelated blobs, backup snapshots, session undo and redo stacks, settings and permissions stay behind. The open project, originals, revision and history stay unchanged. Undo cannot remove the new folder.

Use a connection with collection access. In the CLI or MCP, call `collect_project` with the current `revision` and a folder `path`, for example `{"revision":7,"path":"Road copy"}`. A preview writes nothing and returns `created: false`, the project filename in `project`, `media_bytes`, `files` and `preview_id`. Each file includes `source`, relative `path`, `bytes` and a SHA-256 `fingerprint`. Repeat the request with that `preview_id` to publish. Success returns `created: true` and the new `project_id`. An existing destination is never replaced. On `conflict`, refresh the project and preview again.

In a trusted script, invoke `ctx.actions.invoke("velto.collect_project", path="Road copy")` alone with `actions.invoke`, `project.read`, `media.read`, `plugins.read`, `files.read` and `files.write`. Read `collection` on the completed job. Pass the reviewed `preview_id` on a separate run. Both calls stay outside script previews and transactions. The [JavaScript client](javascript.md) uses the same two requests.

After building the CLI and engine, run `python tools/collect_project_tests.py` to check the [isolated workflow](../tools/collect_project_tests.py) using temporary folders and placeholder bytes.

### Project templates

1. Set up the tracks, sounds, routing and mix you want to reuse. Save any Source draft, then choose **File → Save as template**. The name is the stable template ID. Use letters, numbers, hyphens, underscores and internal spaces, up to 120 UTF-8 bytes. Saving leaves the current file, revision and undo history unchanged.
2. Choose **File → New from template**, select the name and enter an unused path such as `first.veltopack`. Use an absolute path or a path relative to the current project directory without `..` components. Press Esc to cancel. **File → New project** still starts a blank project.
3. Repeat with `second.veltopack`. Each package has a fresh project ID and retains the template's comments and internal object IDs. The desktop opens the new project in a separate session. The original session keeps its undo history.

The engine stores `project-<id>.velto-template` files in the `templates` directory beside the active settings file. Choose another settings directory for a separate collection. The engine never overwrites a template. If a name or destination is taken, choose another. A stale revision, a missing or invalid template, or a failed write leaves the current project open. Template files contain project text. The engine copies referenced [state resources](plugin-history.md) separately. Templates cannot grant permissions or launch scripts. Run any [trusted initialization action](automation.md) separately after creation. Templates do not store media bytes. Use `pack_project` for projects with current or retained media.

### Automatic backups and crash recovery

The engine uses a write-ahead log (WAL) and periodic workspace snapshots to recover unsaved edits independently of the undo history. These recovery records do not create Git commits.

If the verified desktop offers recovery of an interrupted workspace, resolve it first. It may contain other people's changes. Unauthenticated clients cannot restore it. With no verifiable base, recovery is isolated. To keep the result, use **File → Save a copy…** with a new `.veltopack` path. The [studio tour](studio.md) explains the choices. Automatic backups are a separate way to recover a copy.

1. After a crash, open any project with the same settings file. Even a project with a syntax error can show **File → Recover backup**. Select a saved version by file, age and revision, enter an unused path such as `recovered.veltopack` and choose **Save recovered copy**. Open the copy separately when ready. Recovery leaves the current project, Source draft, selection and undo history in place.
2. In the API, use the backup `id` from `list_backups` and the **current session revision** from `get`. The backup revision identifies the saved version. Relative paths start in the active project folder. Choose an existing directory outside the backup store. Original paths, existing files, parent traversal, links and file streams are refused. Stale revisions return `conflict`. A damaged source or missing or corrupt resource prevents publication.
3. **Settings → Backups and History → Automatic backups** controls the interval and number of copies. Select **Apply backup settings** to save. The equivalent `set_settings` argument is `{"backups":{"enabled":true,"interval_seconds":300,"keep":10}}`. These defaults apply when omitted. Choose an interval of 1 to 86400 seconds and keep 1 to 100 copies. Disabling automatic backups leaves existing copies available.

The engine schedules the first valid saved version on opening, then takes the latest changed version at each eligible interval. A change to the resource pool, including an unused version or protection flag, counts even if the project text is unchanged. Rapid edits can fall between snapshots. Unsaved drafts, session state and trust decisions are excluded. An invalid project or settings file suspends new snapshots. Check `backup_error` in `get`, `sync` or `list_backups` after a failed attempt. The engine retries without adding an undo step.

For `settings.json`, the engine stores backups in `settings.backups` beside the settings file. Keep this entire directory together. Each published copy includes the saved text, a separate resource manifest, unused versions, protection flags and verified [plugin state resources](plugin-history.md), including unknown component and controller bytes. The engine publishes metadata last and ignores incomplete records. Retention applies to each original path and persisted project ID. Projects without a saved ID use the path across restarts. Rotation removes old records and source files after a successful backup and leaves all shared blobs intact. Recovery loads no plugin or script. See [script permissions](automation.md). Text backups exclude media bytes. Recovery refuses to publish a package if even a retained version needs missing media. Keep a separate full package copy for such projects.

### Project files, MIDI, and audio

Open `.veltopack` files through the Manager. Each project has its own session, selection and undo history. Relative output paths resolve beside the outer package. Use `.mid` or `.midi` for MIDI and `.wav`, `.aiff` or `.aif` for audio. Choose unused destinations.

- **Add controls only** in **File → Import MIDI** inserts CC (including CC1 modulation, CC11 expression and CC64 sustain), pitch bend and channel pressure at the playhead on the selected track. `import_midi_controls` defaults to destination `beat` 0 and source `from_beat` 0. Optionally select a `channel` from 1 to 16. Velto combines file tracks by channel and target. Unless a message occurs at the start, it carries the last earlier value forward. It aligns quarter notes and trims the curves at the project end. Overlapping instances on the same target reject the whole edit.
- **Replace arrangement** runs `import_midi` and requires at least one complete note. It creates a track and full-length clip per track/channel pair with notes or controls and returns to beat 0. Both imports accept format 0 or 1 with ticks per quarter note, tempo changes and bar-aligned meter changes. Limits include 4 MiB, 500,000 messages, 100,000 notes, 20,000 control events and 16,384 time map changes. Program changes and device messages are omitted.
- **MIDI export** writes format 1 at 480 ticks per quarter, including muted tracks. It uses `midi_channel` for imported notes and otherwise assigns channels in track order, skipping 10. Each control uses its own address. At one tick, releases precede controls and then note attacks. CC11 leaves onset velocity alone. Only a velocity curve changes the exported velocity. Tempo ramps become steps. Continuous control segments are sampled 32 times per quarter, with up to 500,000 samples and 20,000 output control events. MIDI stores messages, so reimport creates held points without the original curve links or handles.
- **Audio export** defaults to stereo 16-bit WAV. Choose [WAV, AIFF, FLAC, MP3, Ogg Vorbis or AAC](export-formats.md) once per batch. Optional [loudness controls](export-loudness.md) apply per file. Offline export excludes playback devices, the preview click and looping. [Realtime export](realtime-export.md) requires the active output and the original connection. Keep the engine running until the queue finishes.
- **Plugin exports.** If an audible route needs VST2, VST3, CLAP or an Audio Unit, check **Request separate plug-in approval for each export** or send `queue_exports` from the local CLI with `request_plugin_hosts: true`. Approve each chain for each file and retry. Without a request the batch is rejected, including via `export_wav`. Live workers and editor gestures are excluded. Use **Tail (frames)** or `tail_frames` to append the same number of frames to every output, from zero by default to 30 seconds at the selected rate. Unprepared media on a required source blocks export.

### Consolidate media clips

Prepare each source, then select complete media placements on one track. In **Inspector → Media clip → Consolidate**, check the start and end beats, enter an unused WAV path and click **Queue consolidation**. Follow the job in **File → Export audio**. A successful replacement prepares an embedded copy in addition to the exported file.

```json
{"op":"consolidate","revision":7,"clips":["voice:a","voice:b"],"start":0,"end":8,"path":"takes/joined.wav"}
```

- **Selection.** Use distinct placement UIDs and an enclosing half-open beat range. The file includes gaps, overlaps and local clip edits. It excludes other placements, track processing, routing, mute, solo and master gain. Partial clips, offline sources, unsupported processing, unknown clip extensions and shared curve bindings on selected clips prevent submission. Normal transaction limits apply.
- **Output.** Choose 44100, 48000 (default) or 96000 Hz. The new stereo 32-bit float WAV must fit the 256 MiB consolidation limit. Use a new path without `..`. The engine keeps the original files and references.
- **Result.** Match the job ID in `status.exports`. `completed` confirms the external WAV. Check `consolidation.committed_revision`, `media_id` and `clip_uid` to confirm the placements were replaced. The engine prepares an embedded copy and keeps the original sources. Direct sessions also save pending changes. In managed sessions, commit your draft separately. One undo restores the placements. If a conflict prevents replacement, the external WAV may still exist. Read `consolidation.error`, refresh the selection and use a fresh destination. Cancel with `cancel_export` before publication.
- **Trusted scripts.** Invoke `velto.consolidate` alone, outside previews and transactions. It requires `actions.invoke`, `project.read`, `project.write`, `media.read`, `files.read`, `files.write` and `exports.write`. The script task returns `export_jobs`. The [JavaScript client](javascript.md) exposes the same operation.

### Freeze and thaw a track

Choose **Inspector → Freeze track** on an eligible track. Follow the job in **File → Export audio**. Success prepares the generated WAV automatically. Direct sessions also save the package, including other pending edits. In managed sessions, commit your draft separately. The package includes the WAV even in symbolic link mode. This requires no media directory grant for the generated file. Reading other external media still requires permission.

```json
{"op":"freeze_track","revision":7,"track":"keys"}
```

- **Scope.** The stereo 32-bit float WAV spans the project without an extra tail. Choose 44100, 48000 (default) or 96000 Hz, up to 256 MiB. A built-in instrument without inserts needs notes only, a direct master output, no sends or incoming routes and only gain and pan automation. For a [track with devices](hosted-freeze.md), capture follows the inserts and precedes the fader and master limiter. Use `request_plugin_hosts: true` for each attempt that needs active plug-ins. Approve each required chain separately, including sidechains. The default is `false`.
- **Commit.** Find the job ID in `status.exports`. On success, `consolidation` reports `freeze_track`, the original `clips`, `committed_revision`, `media_id` and `clip_uid`. A failed or cancelled job leaves the track intact. Undo restores the original track in one step. The desktop labels generated audio with the track name and a localized frozen suffix. Continue to use the returned IDs and package paths for automation.
- **Restore.** Original `clip` and `media_clip` rows become `frozen_clip` and `frozen_media_clip` with the same UIDs. Only the generated `media_clip` in `track.clips` plays. `track.frozen_clips` retains the originals and their references. Filter `tracks` with `{"frozen":true}`. Choose **Thaw track** or call `thaw_track` with the current revision and track ID, even if the WAV is missing. Thaw restores original placements and device bypass settings in one undoable step. The WAV stays in the package.
- **Trusted scripts.** Invoke `velto.freeze_track` or `velto.thaw_track` separately, outside previews and transactions. Both require `actions.invoke`, `project.read` and `project.write`. Freeze also requires `files.read`, `files.write`, `media.read` and `exports.write` and returns `export_jobs`.

### Export aligned stems and manage the queue

In **File → Export audio**, choose **Full mix** or **Tracks and buses**. Pick a folder, edit the individual names, select a range and sample rate, then click **Add to queue**. To export two tracks and their bus, select all three. Each file starts at the same project time, even if the first note occurs later. The bus already contains its inputs, so playing all three together can double those signals.

For the same operation from a client, supply the current revision and the actual track IDs. This example assumes that `keys` and `pad` feed `group`.

```json
{
  "op": "queue_exports",
  "revision": 17,
  "start": 0,
  "end": 16,
  "sample_rate": 48000,
  "outputs": [
    {"source": "keys", "path": "01-keys.wav"},
    {"source": "pad", "path": "02-pad.wav"},
    {"source": "group", "path": "03-group.wav", "through_master": true}
  ]
}
```

- **Range.** Use zero-based beats in the meter's denominator unit. The start is inclusive and the end exclusive. Omit both for the entire project. Each boundary rounds to the nearest absolute sample frame at the selected rate. MP3 supports 44100 and 48000 Hz. Other formats also accept 96000 Hz. The worker preserves leading silence and notes already sounding at the start.
- **Signal.** Omit `source` for the complete mix including master gain. A stem includes the selected channel's own clips and upstream inputs, with their gain and pan. **After channel fader** (default) stops there. **Through master** (`through_master: true`) adds downstream bus gain and pan and the saved master gain, excluding siblings and downstream instruments. Both paths apply the original mute and solo rules first, so even a downstream mute can silence the file. The 64-voice limit applies separately to each isolated render.
- **Order and lifetime.** One worker runs at a time. Higher `priority` (−128 to 127, default 0) runs first without interrupting a running job. Ties follow submission order. The session retains up to 128 jobs, discarding the oldest finished entries as space is needed. Jobs keep their original project revision, text and mix across edits and project switches. Restarting the engine clears the queue. These operations leave project history unchanged.
- **Results.** Match `jobs` against `status.exports[].id`. Check `state`, `written` out of `frames`, `path`, `attempt` and `error`. Only `completed` confirms publication. The `export` event topic reports each terminal job. A running cancellation passes through `cancelling` before `cancelled`. The shorter `status.export` summarizes the active or most recently processed file.
- **Failures.** An invalid range, unknown ID, stale revision or duplicate pending path rejects the request. A disk error or existing file fails that job while others continue. In **Retry**, edit the path if needed and click **Queue again**. Relative retry paths use the original project's folder. Existing files are never replaced.

### Saving, conflicts, and hot reload

Use `get` to check the target package in `result.document.file`. The following direct session example reads the working revision and changes the tempo to 132 BPM. To keep the edit, save the package from the desktop or send `save_package` with the new revision.

```powershell
$read = & $velto source | ConvertFrom-Json
if (-not $read.ok) { throw $read.error }
if ($read.result.error) { throw $read.result.error }
@{ revision = $read.result.revision; tempo = 132 } |
    ConvertTo-Json -Compress | & $velto set_tempo -
```

- **API edits.** Read `source` and submit the returned `revision` with your edit. You can check a proposed full file with `validate` first. The engine validates the new text and checks the original file on disk before saving. If you receive `conflict`, read the latest text, merge your changes, and retry. Reusing stale text with a newer revision can overwrite someone else's work.
- **Concurrent writes.** Submit all edits to the same engine. The last disk check and the rename are separate operations. Keep other tools out of the private workspace. If the outer package changes, preserve both versions and follow [package recovery](project-packages.md).
- **Hot reload.** The engine watches the private working text about every 100 ms. After two matching reads it checks the file again. This can detect same-size changes and replacements. It removes a leading UTF-8 BOM on read and writes changed text without a BOM. The outer `.veltopack` is a binary archive. Never write plain text to it.
- **Recovery.** Check `document.error`. A syntax error updates `source` but keeps the last valid `project`, or `null` if none has loaded. Repair the draft in **Source** or use `apply` or `replace` to produce valid source. Until then, `set_tempo` and `set_track` fail. A read error leaves the previous source in place and blocks all project writes through the API. Restore a readable file, wait for reload, then fetch `source` again.
- **Session state.** Direct clients share one history. In managed sessions undo and redo belong to the workspace. Saving the package preserves both stacks. An accepted external change to the working text, including a read or syntax error, advances the revision and clears undo and redo. The playhead and selection reset on restart. The [workspace history settings](studio.md) control how much history to retain.

### Read an undo or redo result

Read `get` and check `status.can_undo` or `status.can_redo`. In a shared workspace, the next step can belong to another Actor. Send the current workspace `revision`. For `undo`, pass `status.undo_id` as `transaction_id`. For `redo`, use `status.redo_id`. This unsigned 64-bit ID is required for managed clients other than the verified desktop. The verified desktop and direct sessions may omit it. If the ID is `null`, there is no step in that direction. If the target changes, refresh and check the new step before deciding whether to continue.

Project history leaves the desktop grid alone. On success, use `result.revision` for the next edit. The desktop notification describes the confirmed edit. CLI and MCP clients can read the same details in `result.history`.

- `id` identifies the original edit. Undo and redo keep this ID. `redo` is true only for a redo. For example, undoing a tempo change with ID 8 can return `{"id":8,"redo":false,"edit":{"operation":"set_tempo","targets":[],"tempo":132.0}}`. The tempo describes the original change. Read the project for the restored value.
- `edit.operation` identifies the edit. `edit.targets` samples up to four object or parameter addresses. Optional `count` counts commands in a batch. A mixed batch can list up to four distinct `operations` in request order. Optional `start` and `end` describe a position or half-open interval in zero-based project beats. `tempo` is in quarter notes per minute.
- `undo_change` describes the original transaction with `redo: false` and records the inverse as a new project edit. Use `list_changes` to check dependencies. In [managed sessions](collaboration.md), undo and redo require `undo`, `edit` and current access to the affected scope. They update the workspace without publishing.

If a purge removed an intermediate snapshot, `edit.operation` can be `restore_snapshot` because the step spans several edits. An empty stack returns `No history available.` When the undo stack is empty, the desktop shows this message each time you press the Undo shortcut. The desktop suppresses duplicate engine replies at the same revision until an undo or redo succeeds. On a revision conflict, refresh the project and check the next step before retrying.

### Reverse one change or restore a saved version

Use `list_transactions` with `{}` to find an applied step by `actor_id` and `name`. For an earlier step, pass its unsigned 64-bit `id` to `revert_transaction` as `transaction_id`. To reverse one Git commit instead, send `list_commits` with `{}`, check the message, author and committer, and pass its string `id` as `commit` to `revert_commit`. A commit can contain several transactions by different Actors.

1. Send `preview: true` with the current workspace `revision`. Inspect `diff`, `changed` and every entry in `conflicts`. Each entry has an `id`, the `current` content and the `original` content from before the selected change.
2. For each conflict, use its exact ID as a key in `resolutions`. Choose `"current"` to keep the current content, `"original"` to reinstate the original, or `{"manual":"replacement text"}` to supply a string. For `project:source`, the choice covers the entire source file. Choosing `"original"` here can replace unrelated later edits. Preview the choices again and check that `conflicts` is empty. Omit `resolutions` if there are no conflicts.
3. When the diff is correct, repeat with the same revision, target and choices and `preview: false`. If the revision changed, preview again. A reversal that changes content creates one new draft transaction. Existing Git commits stay intact. Review the draft before saving or submitting it.

For example, these WebSocket messages show how to resolve one conflict. Substitute the actual revision, transaction ID and returned conflict ID. Send one message at a time.

```jsonl
{"op":"revert_transaction","revision":19,"transaction_id":12,"preview":true}
{"op":"revert_transaction","revision":19,"transaction_id":12,"preview":true,"resolutions":{"CONFLICT_ID":"original"}}
{"op":"revert_transaction","revision":19,"transaction_id":12,"preview":false,"resolutions":{"CONFLICT_ID":"original"}}
```

**Back up a version.** In a managed session, check `can_tag` and `can_restore` separately from `can_save`. Call `set_snapshot_tag` with `{"name":"before-mix","commit":"COMMIT_ID"}`, substituting a commit ID from `list_commits`. An existing name is rejected to protect the tagged snapshot. Check `tags` on the commit. To remove the tag, explicitly send `{"name":"before-mix","commit":null}`.

**Restore a whole version.** For `restore_snapshot`, pass the selected commit ID as `commit` with the current `revision` and `preview: true`. Check the diff and preserve pending work before repeating with `preview: false` to replace the workspace contents. For a separate copy from an automatic backup, use `recover_backup` with a backup ID and a new path.

### WebSocket and MCP

The engine listens on the loopback interface at `ws://127.0.0.1:47351/v1` by default. It rejects requests with an `Origin` header, including browser WebSocket connections. Send one JSON object per WebSocket text message, such as `{"op":"get"}`.

Use `set_settings` to change the desktop language. Commands accept the arguments listed in `describe`. A top-level `lang` argument is invalid.

The CLI prints one JSON response per command. Success sets `ok` to `true` and puts the data in `result`. Failure sets `ok` to `false` and includes `code` and `error`. Only errors from the engine session include `revision`. Argument (`cli`), connection (`transport`), and request decoding (`bad_request`) errors omit it. The CLI exits with a nonzero code on failure.

For an ordinary session, use the fixed-port configuration below. Start the engine first. Then configure an MCP client to launch `velto-cli --port 47351 mcp` over stdio. This example assumes you ran `Start-Velto.ps1 -Port 47351` in `D:\Velto`. Set `command` to the CLI beside your engine (`target/debug/velto-cli.exe` for the manual build above) and the port in `args` to the one serving your project.

```json
{
  "mcpServers": {
    "velto": {
      "command": "D:/Velto/target/use/velto-cli.exe",
      "args": ["--port", "47351", "mcp"]
    }
  }
}
```

The MCP bridge reads and writes one JSON-RPC message per line. Include a string or integer `id` in tool requests. Notifications without an `id` never execute tools. `tools/list` returns the engine's own list of operations. For a forwarded `tools/call`, `result.content[0].text` contains the complete JSON response as a string. Operation or connection failures set `result.isError` to `true`. A malformed call, such as one missing the tool name, returns a JSON-RPC error. Connect only trusted clients because these tools can write to the project.

## Current limits

- **Audio** uses the built-in synthesizer by default. With the [Windows x64 host](plugin-host.md) (built-in VST2 and CLAP or optional VST3 bridge), choose **Start chain…** or **Start isolated…** on a placed device in **Inspector → Plug-in devices**. The verified desktop starts and restarts local plug-ins without a Velto prompt. Other eligible local GUI and CLI clients need confirmation for each untrusted plug-in. [Saved trust](plugin-host.md) can cover live loading and editor access. Offline export still requires separate approval. Use prepared media on a separate track from hosted instruments. Playback, live notes on internal tracks and monitoring open the selected output on demand. Check `status.devices` and `status.audio_error` for stream details and errors.
- **[MIDI ports](midi-ports.md).** Open **Settings → MIDI ports and Learn**, refresh, then connect the desired port. For other clients, share specific ports with `-MidiPorts` at launch. Use `list_midi_ports`, `connect_midi_port`, `read_midi_events` and `disconnect_midi_port` to manage connections. The verified desktop can also save an input route with `remember_midi_input`.
- **[Physical routing](physical-routing.md).** Choose a named device and ordered, one-based channels. `bus_outputs` assigns exclusive output channels by project and track. After the first successful playback reply, check `status.devices.active_bus_outputs`. An empty list may be omitted. Unassigned channels stay silent. After a disconnect, verify the route and rearm explicitly.
- **[MIDI Learn](midi-ports.md)** in **Settings → MIDI ports and Learn** maps notes and CCs to actions or CCs to track gain and pan. Read and replace `desktop.midi_bindings` with `get_settings` and `set_settings`. A mapping never grants device access.
- **Project text** is limited to 4 MiB per file and 16 KiB per line. A project can hold up to 1,024 tracks and 20,000 clips. The source patterns and the expanded arrangement each have a limit of 100,000 notes.
- **Persistence** covers project text, referenced resources, automatic backups and local settings. Session state lives in memory, and external writers can still race the final file replacement as described above.

## Tests

Run the unit and end-to-end tests from the repository root. The end-to-end test requires Python 3.10 or later and uses only the standard library. It launches the engine, CLI, and MCP bridge from Cargo's debug output directory (normally `target/debug`) with a temporary project, a separate settings file, and a free port.

```powershell
cargo test --workspace --locked
cargo build --workspace --locked
python .\tools\e2e.py --gui
```

The end-to-end test checks the operation list, reads and writes across clients, persisted settings, external saves, syntax error recovery, revision conflicts, undo and redo, and shared transport state. With `--gui`, the test also renders egui in memory, clicks the language option, runs a seek from the Actions panel and checks both results through MCP.

After building, run `python .\tools\e2e.py --no-audio --gui` to check settings, scripts, transactions and shortcuts without playback or rendering. The test sends the keyboard messages captured in egui to an input-only engine over WebSocket. It checks layer and track changes, key releases and disconnects without opening an audio device. Use `--events-only` separately for [event subscriptions](events.md).

Run `python .\tools\resource_tests.py` to check resource retention in a temporary project. The CLI and MCP undo and redo a shared pattern, change its protection without changing the source text and recover both versions into separate projects. The test checks that the reopened copies can reuse the original pattern ID and resolve the same external file. It never opens an audio device or runs a purge.

For a separate, silent check of media and shared curves, run these commands from the repository root. Omit `--gui` to run only the CLI and MCP checks. The script starts a private engine on a fresh loopback port for each session. It accepts no project path and only purges data it creates in temporary directories with separate settings.

```powershell
cargo build --locked -j 1 -p velto-engine -p velto
python .\tools\resource_pool_tests.py --gui
```

- Undo and redo creation, remove two placements one at a time, then check that both content versions survive history eviction and reopening. Reuse the older versions by ID.
- Reject superseded, stale and spent previews. Require separate consent to remove the listed undo and redo states, then undo an unrelated edit. Check protection, incomplete and recoverable backups, and the exact bytes around interleaved curve declarations. The external file is a test marker.
- With `--gui`, simulate clicks in Resource Manager to review and cancel a purge, reuse a retained media reference and find its new user. The CLI checks the placement and MCP undoes it.
