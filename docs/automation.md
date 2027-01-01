# Automating Velto

English | [中文](automation.zh.md)

[Documentation](README.md) · [User guide](guide.md) · [Studio tour](studio.md)

An action has a stable ID, an input schema, and a handler. Run the same action from the desktop or CLI. A user action can also appear as a tool in MCP when its manifest explicitly enables it. Start with the [example action](../examples/actions/humanize_notes.py), which changes only the velocities of selected notes.

## Run the example on a copy

**Trust the code before you run it.** Review the Python source and the [manifest](../examples/actions/trusted.json) together. The engine starts a separate interpreter with isolated imports. The script still runs with your operating system account's access. Manifest permissions govern what the engine provides and accepts through the SDK. They cannot prevent arbitrary Python code from accessing local files or the network.

1. Install Python 3.10 or newer on `PATH`. In PowerShell at the repository root, build the programs and copy the factory package to a temporary path. Start the engine directly with the reviewed manifest and separate settings. Choose an unused port and use it in both terminals.

```powershell
cargo build --workspace --locked
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\assets\templates\Sketch.veltopack -Destination "$demo.veltopack"
.\target\debug\velto-engine.exe "$demo.veltopack" --desktop --settings "$demo.json" --port 47352 --actions .\examples\actions\trusted.json
```

2. In the piano roll, select notes in a clip and press **Ctrl+Alt+H**. The `notesSelected` condition requires a selection. The example uses a maximum velocity change of 6 and seed 0 by default. Each new velocity is between 1 and 127 and differs from the original. A single undo restores the batch.
3. To run without a GUI selection, open another PowerShell terminal at the repository root. The commands below inspect the action, query the first note and its revision, and pass that note's ID explicitly. Use the revision returned by the same query that supplied the IDs.

```powershell
$cli = '.\target\debug\velto-cli.exe'
$port = 47352
& $cli --port $port list_actions
'{"id":"user.humanize_notes"}' | & $cli --port $port describe_action -
$query = '{"entity":"notes","fields":["id","track","clip"],"limit":1}'
$page = $query | & $cli --port $port query - | ConvertFrom-Json
if (!$page.ok) { throw $page.error }
$note = $page.result.items[0]
if (!$note) { throw "The project has no notes." }
$request = @{
    id = "user.humanize_notes"
    revision = $page.result.revision
    selection = @{track = $note.track; clip = $note.clip; note_ids = @($note.id)}
    arguments = @{amount = 5; seed = 42}
}
$start = $request | ConvertTo-Json -Depth 6 -Compress | & $cli --port $port execute_action - | ConvertFrom-Json
if (!$start.ok) { throw $start.error }
$job = @{job = $start.result.job} | ConvertTo-Json -Compress
do {
    Start-Sleep -Milliseconds 100
    $reply = $job | & $cli --port $port get_actions_status - | ConvertFrom-Json
    if (!$reply.ok) { throw $reply.error }
    $task = $reply.result.tasks[0]
} while ($task.state -eq "running")
$task | ConvertTo-Json -Depth 6
```

A job number confirms that work started. Check the final state, result, logs and error. `base_revision` records the launch revision. On completion, `revision` reports the current project revision. To cancel a running job, send its number to `cancel_action`. On a revision conflict, read the selection and revision again before retrying. Edits update the working copy. To keep them, choose **Save** in the desktop's **File** menu. Stop the example engine with Ctrl+C in the first terminal.

For a script preview, pass `preview: true` to `execute_action`. The trusted script runs once. The engine validates its project edits and returns them in the completed job's `edits` without saving. Preview rejects requests for transport or UI effects. It cannot prevent effects outside the SDK. For a nonempty proposal, pass the job's `revision` and `edits` to `preview_transaction` to inspect the text, then to `transaction` to commit the exact batch. Discarding a proposal requires no undo.

## Choose what to install

Use `--actions` to specify the manifest the engine loads at startup. Opening a project does not authorize scripts inside it. Relative script paths resolve from the manifest directory. A manifest can include up to 128 user actions and must fit in 512 KiB.

| Field | Meaning |
| --- | --- |
| `id`, `name`, `description` | Use a unique `user.` ID of at most 96 ASCII letters, digits, dots, underscores, and hyphens. Name and describe the action for users. |
| `path`, `sha256` | Provide the file path and lowercase SHA-256 digest of the exact Python source bytes (UTF-8) or Rust binary. The engine runs a verified snapshot. |
| `rust` | For Rust only, provide a package `id`, a three-part `version` string such as `"1.0.0"`, `abi: 1` and a `runtime`. Each Rust action must request at least one permission and list each permission only once. |
| `edits` | For a macro, supply a nonempty list of edit commands. Omit this field entirely for Python and Rust handlers. |
| `permissions`, `expose_to_mcp` | Request only necessary capabilities. MCP exposure defaults to false. The example requests `selection.read` and `project.write` and explicitly enables MCP. |
| `when`, `shortcut`, `category` | Set the availability condition, default shortcut, and grouping. The example uses `notesSelected` and `Ctrl+Alt+H`. |
| `inputSchema`, `panel` | Declare an object of named arguments. The example maps an integer slider to `amount` and accepts an integer `seed`. The engine checks required keys, declared types, enumerations, and numeric bounds. |
| `timeout_ms` | The default is 5,000 ms. The engine limits the timeout to a minimum of 50 ms and a maximum of 60,000 ms. |

Changing even line endings changes the script digest. Review the updated code before replacing the approved hash. To inspect the example digest in PowerShell, run the following command.

```powershell
(Get-FileHash -Algorithm SHA256 -LiteralPath .\examples\actions\humanize_notes.py).Hash.ToLowerInvariant()
```

## Check Rust action approval

Use a relative `path` under the manifest directory with `/` between components. Choose a regular file of 1 byte to 64 MiB. Set `rust.runtime` to `wasm` for `.wasm` or `process` for `.exe`. For `native`, use `.dll` on Windows x64 or `.dylib` on macOS with Apple silicon. Actions with the same `rust.id` must share one version, runtime, path and binary digest. For packages installed together, review the [combined manifest](packages.md).

Check `rust_extensions` in `list_capabilities` for the ABI, approval method and availability of in-process native calls. In `list_actions` and `describe_action`, a Rust action has `kind: "script"`, a handler such as `rust_wasm` and public `rust` metadata. The engine omits the file path and digests. It verifies the binary again on each call, so a listed action can fail if its file changed.

Approval covers every byte of the manifest, including whitespace and permissions. If a reload fails, check `error` and `catalog` in `list_actions`. Only built-in actions remain available, and the engine rejects pending results from the previous catalog. Restoring the approved manifest and files lets the next successful reload restore access. To keep intentional changes, review the files, update any changed file digests and restart with the new manifest digest. Omit `--approve-rust-extensions` if you removed all Rust actions.

## Write one Rust handler for three runtimes

The [example library](../examples/rust-extension/src/lib.rs) uses the [Rust SDK](../sdk/rust/src/lib.rs) to export one handler with `export_extension!(run)`. WebAssembly and Windows x64 DLL builds expose the ABI 1 entry. The [standalone program](../examples/rust-extension/src/main.rs) calls the same handler through `run_process()`. Choose one runtime per installed package.

- Read arguments with `ctx.args::<T>()`. The example reads the title and selection from a permission-filtered snapshot with `project.read` and `selection.read`. If your action also needs events, request `events.read` and handle `None` for `ctx.events()?.page` even when a cursor is available.
- To rename a track, request `project.write` and use `proposal.transaction(|tx| tx.rename_track(track_id, name))?`. Pass a stable track ID and a nonempty, single-line name. A failed group contributes no edits. Returning `Err` from the handler discards the whole proposal.
- All successful groups in a call share one revision and a total limit of 4,096 proposed edits. The engine checks permissions and revision before committing accepted edits in one undo step.

## Run a Rust action in WebAssembly

1. Review the [example action](../examples/rust-extension/src/lib.rs) and its requested permissions. With the Rust target `wasm32-unknown-unknown` installed, run `cargo build --locked --release -p velto-extension-example --lib --target wasm32-unknown-unknown`. Put `velto_extension_example.wasm` beside a copy of the [manifest template](../examples/rust-extension/actions.template.json).
2. Set `sha256` to the lowercase SHA-256 digest of the module. Review the finished manifest, then hash its exact bytes separately. Start the local engine directly with a project copy, separate settings, an unused nonzero port and `--actions <manifest> --approve-rust-extensions <manifest_sha256>`. Review and renew approval after either file changes.
3. Call `execute_action` with `id: "user.rust_demo"` and empty `arguments` to read the title and selection. To preview a rename, pass `arguments: {"track":"keys","name":"Rust Keys"}` with a real track ID, the current `revision` and `preview: true`. Inspect the `edits` in the completed job before committing them as one undoable transaction. Pass the new `revision` from `transaction` to `save_package` to write the working copy to the project package.

Each call gets a fresh [WebAssembly instance](../engine/src/scripts/rust/wasm.rs). ABI 1 requires wasm32 `memory`, `velto_alloc_v1` and `velto_extension_v1`. The worker rejects start functions and all imports, including WASI. It accepts modules up to 64 MiB, requests up to 32 MiB and replies up to 1 MiB. It limits linear memory to 128 MiB. Both allocations and the action share 50 million fuel units. The worker checks cancellation and deadlines between execution slices. Parsing and instantiation may finish before it can stop.

## Run a trusted Rust DLL on Windows x64

**Only use a DLL you trust with the engine and your account.** Loading it can run native initialization code. A fault can terminate the engine. Preview checks proposed edits but cannot prevent file or network access.

1. Review the same [example](../examples/rust-extension/src/lib.rs) and build it with `cargo build --locked -p velto-extension-example --lib`. Place `velto_extension_example.dll` from the debug output beside a fresh copy of the [manifest template](../examples/rust-extension/actions.template.json).
2. Set `rust.runtime` to `native`, `path` to `velto_extension_example.dll` and `sha256` to the lowercase SHA-256 of the DLL. Review the completed manifest and calculate its own SHA-256. For a [local package](packages.md), installation also requires `--allow-native`. Review the manifest the store generates and use its digest for startup.
3. Start the engine directly with a project copy, separate settings, an unused nonzero port and `--actions <manifest> --approve-rust-extensions <manifest_sha256>`. Use the same `user.rust_demo` read and rename preview as above.

For each call, the engine rechecks the DLL digest and loads a [private copy](../engine/src/scripts/rust/native.rs) on a worker thread. The [SDK](../sdk/rust/src/lib.rs) exports the synchronous ABI 1 entry `velto_extension_v1`. Finish all work before returning and retain no buffer pointers. The DLL, request and reply limits are 64, 32 and 1 MiB respectively.

Cancellation or timeout discards the result. A call already in progress can continue. The engine holds the module and worker slot until the call returns, then releases its reference and attempts to remove the copy.

## Run the Rust example as a separate program on Windows x64

The program runs with your account's file and network access. Review the code before approving it. Each call starts a fresh process. Reserve standard output for the SDK's reply and use `proposal.log` for messages.

1. Build with `cargo build --locked -p velto-extension-example --bin velto-extension-process`. Place `velto-extension-process.exe` from the debug output beside a copy of the [manifest template](../examples/rust-extension/actions.template.json).
2. Set `rust.runtime` to `process`, `path` to `velto-extension-process.exe` and `sha256` to the lowercase SHA-256 of the executable. If you use [local packages](packages.md), include `--allow-process` when installing and review the generated manifest.
3. Follow the local startup and preview steps for WebAssembly. Pass the digest of the exact `--actions` manifest to `--approve-rust-extensions`. If you installed a package, use `trusted_sha256` from `check --show-manifest`. Check that `user.rust_demo` proposes one `edit_track` command before committing the rename.

The [process runner](../engine/src/scripts/rust/process.rs) starts a verified copy with no arguments in a temporary working directory. The [SDK](../sdk/rust/src/wire.rs) reads one request from standard input and writes one reply to standard output. Each frame starts with a four-byte unsigned little-endian length followed by that many bytes of UTF-8 JSON. The request and reply limits are 32 MiB and 1 MiB respectively. End each stream after its frame. The engine discards standard error. A trailing newline on standard output, a descendant keeping the pipe open after the program exits, or a nonzero exit code can invalidate an otherwise complete reply.

Use `get_actions_status` with the job number to check the outcome. If `cancel_action` accepts a pending job, its state becomes `cancelled`. A timeout or invalid reply produces `failed`. Neither outcome applies the proposed edits. The engine can report cancellation or timeout before the worker finishes stopping the processes and removing temporary files. Cancellation cannot undo external actions already performed by the program.

## Keyboard layers and timed MIDI

Use `list_actions` and `describe_action` to inspect the IDs and argument schemas used by the SDK. MCP lists only exposed actions. A project, a saved layout and a binding cannot install a script or grant a permission. Grant only the permissions each action needs in the local trusted manifest.

| Permission | Access |
| --- | --- |
| `ui.read` | Read `ctx.keyboard.available`, `window`, `active_layer`, `stack`, effective `midi` defaults and saved layer IDs in `layers`. Specify `execute_action.window` or use the focused window. |
| `ui.write` | Call `ctx.keyboard.activate_layer("piano")` to replace that window's temporary stack. Use `"default"` to clear it. |
| `keyboard.write` | Call `create_layer` and `bind` to append to local preferences, even with the desktop closed. |
| `midi.write` | Read `ctx.midi.time_us` and schedule or cancel timed notes on internal tracks. This permission grants no external device access. |

This action needs the first three permissions. It creates the layer once and activates it when a desktop is available.

```python
def run(ctx):
    if "lead" not in ctx.keyboard.layers:
        ctx.keyboard.create_layer("lead", "Lead", extends="piano")
        ctx.keyboard.bind("lead", "ctrl+k ctrl+j", "midi.note",
                          id="accent", when="windowFocus",
                          args={"note": 60, "velocity": 116})
    if ctx.keyboard.available:
        ctx.keyboard.activate_layer("lead")
```

The engine validates the entire keyboard batch before saving. The [keyboard rules](keyboard.md) apply to layer options and shortcuts. Pass a scale and physical key order in `mapping`, or multiple track IDs in `midi.targets`, when creating a layer. A press binding can include `tap_hold` with a layer ID and a threshold in milliseconds. Duplicate IDs fail. Omit the binding ID to allocate one. The completed job reports `keyboard.saved` and any `requested_layer`. Check the next `get_context` for the actual active layer. Temporary UI requests, including panel, tool and overlay changes, fail with `unavailable` without a current view for that window. Project edits work independently.

**Schedule a note.** A separate action needs only `midi.write`. Call `ctx.midi.play_note(60, duration_ms=250, velocity=100, channel=1, target="selected_track", delay_ms=100)`. The script can return without waiting for the note to end. The engine resolves the track when it processes the batch. Set `duration_ms` to a value between 1 and 60,000 ms and choose one way to specify the start.

- `delay_ms` ranges from 0 to 60,000 ms and defaults to 0. The engine counts all delays in the batch from the same instant after it prepares live input.
- `at_us` is an absolute time in microseconds on the engine's monotonic clock. Use `ctx.midi.time_us` and allow time for the worker to return and the engine to prepare input. At validation, a time in the past or more than 60 seconds ahead returns `invalid`. If any absolute start time passes during preparation, the engine rejects the entire batch with `unavailable`.

**Check the schedule.** The completed job lists `schedule`, `at_us` and `release_us` in `midi.notes` in request order. The control loop dispatches timed notes across batches in deadline order. At the same microsecond, releases come first, then starts. Within each group the engine keeps acceptance order. A late start keeps its original release time. If that time has arrived, the engine skips the unstarted note. These rules apply to timed notes only. They guarantee neither sample accuracy nor ordering relative to hardware input.

**Cancel a note.** Call `ctx.midi.cancel(schedule)` from a later run with the same script action ID to cancel a pending or active note. A run invoked through MCP can cancel only schedules created through MCP. The engine skips nonmatching requests. In the completed job, `midi.cancelled` counts only the schedules actually cancelled. Stop clears all pending and active timed notes.

**Batch limits.** Submit up to 64 keyboard operations, note starts or cancellations per batch. Keep the three kinds separate from each other, previews, edits and other actions. They leave project history unchanged. Pending and active timed notes share the session's 64 live voices with other live input. For each note, the engine reserves one voice and queue space for both start and release. If it runs out of capacity, it returns `busy`.

## Write a Python action

Define `run(ctx, **kwargs)` or declare the accepted arguments by name. Return a JSON-compatible value. The [Python SDK](../tools/velto_sdk/__init__.py) provides immutable snapshots with attribute and key access. Arrays become tuples. The engine supplies data according to the granted permissions. No worker has a live reference to the engine's project.

```python
def run(ctx, velocity=96):
    notes = ctx.selection.notes
    if not notes:
        raise ValueError("Select notes first.")
    with ctx.transaction("Set velocities") as tx:
        for note in notes:
            tx.update_note(note, velocity=velocity)
    ctx.log(f"Processed {len(notes)} notes.")
    return {"count": len(notes)}
```

- **Inspect the snapshot.** Use `ctx.revision`, `ctx.selection`, `ctx.project`, `ctx.transport`, `ctx.mixer`, `ctx.graph`, `ctx.ui`, `ctx.trigger`, `ctx.capabilities`, and `ctx.events` as available. Use a note's `id` to address that instance. Its `source_id` refers to the underlying pattern note. With `selection.read`, `ctx.selection.notes` freezes the selected occurrences across tracks at launch. Use each note's `track`, `clip_uid` and `id` for instance edits, `project_start` for alignment and `start` for clip-relative edits. Use `scope="pattern"` only for intentional shared edits. Group repeated references by `source_id` before changing each source once. See [selection and time ranges](guide.md).
- **Identify the project.** With `project.read`, check `ctx.project.id_persisted` before saving references such as `(ctx.project.id, note.id)` across sessions. To save a temporary ID, use `tx.edit("persist_project_id")` or `ctx.actions.invoke("velto.persist_project_id")` with `project.write`. Both support preview. Read the updated snapshot on the next invocation.
- **Propose edits.** Within a transaction use `tx.update_note`, `tx.add_note`, `tx.delete_note`, `tx.set_track`, `tx.set_key_map`, `tx.route`, or `tx.edit(op, **fields)`. An exception rolls back that block. Nested blocks are unsupported. The worker returns all successful blocks as one proposed batch, which the engine checks before saving.
- With `project.read`, discover track addresses in `ctx.project.parameters` and read points from `track.get("automation", ())`. With `project.write`, use `tx.set_parameter(address, value)` inside a transaction to set the base value or add `record_at=2.5` to record a point. `tx.edit_automation(address, "update", point_id="fade", curve="hold")` changes the outgoing curve.
- For [bound offline plugin parameters](adapters.md), add `plugins.read` to `project.read` to include rows in the same snapshot. A write or preview via `tx.set_parameter` needs both `project.write` and `plugins.write`. A nested macro and its caller each need the write permissions. Use one instance per transaction. These permissions cannot bind an instance or load code.
- [Simulated editor fields](adapter-runtime.md) also require `windows.control` for discovery, reads, previews and writes, including nested macros. Use the returned address for the current editor generation. This permission never opens an editor or grants access to another window.
- **Inspect or reverse history.** With `actions.invoke` and `project.read`, invoke `velto.list_transactions` or `velto.list_commits` alone and inspect `history` on the completed job. Invoke `velto.undo` or `velto.redo` with the expected `transaction_id`. For a managed workspace, use `velto.revert_transaction` or `velto.revert_commit` with `preview: true` first. Changes and reversal previews require `project.write`, `plugins.read`, `plugins.write` and `media.read` as a history step may include device state and media. Run each request separately from edits and script preview. Saving remains a separate user decision.
- **Schedule actions.** `ctx.actions.invoke("velto.seek", beat=4)` and `ctx.actions.seek(4)` enqueue the same request. Other helpers include `play()`, `pause()`, `stop()`, and `select(track, clip)`. For desktop changes, `ctx.ui.show_panel(panel)` and `ctx.ui.set_tool(tool)` request UI actions. These calls are deferred and require the corresponding permissions.
- **Customize exports.** Grant `actions.invoke` and `exports.write` to allow one `velto.queue_exports`, `velto.export_wav`, `velto.cancel_export` or `velto.retry_export` call per run. Keep it separate from edits and transport changes. With `project.read`, build `outputs` from `ctx.project.tracks` in the desired order and choose a path per source. For example, `ctx.actions.invoke("velto.queue_exports", outputs=outputs, priority=5)` uses the invocation revision. The script task returns `export_jobs` IDs on submission. Read `ctx.transport.exports` with `transport.read` on a subsequent run or use the [queue API](guide.md) to check completion.
- **Project templates.** With `templates.read`, `ctx.templates` lists the template IDs available at launch. Add `files.write` to call `ctx.actions.invoke("velto.new_from_template", id="Band", path="first.veltopack")`. Choose a new package path. Saving with `ctx.actions.invoke("velto.save_template", id="Band")` requires `project.read` and `templates.write`. Queue either file operation alone. The engine checks the job's starting revision. The `new_from_template` command returns `created: true`, `revision` and the absolute package path in `project`. The current session stays on the original project. For ordinary use open the new package through the [Manager](collaboration.md). To run a Python initializer, start a separate direct session for the new package and explicitly load the reviewed manifest with `--actions`.
- **Recover a backup.** Grant `backups.read` only to scripts that may see local backup metadata, including original paths across projects. Choose an entry from `ctx.backups`. Calling `ctx.actions.invoke("velto.recover_backup", id=entry.id, path="recovered.veltopack")` also requires `actions.invoke` and `files.write`. Choose an unused package path and submit the request alone, outside preview. The engine checks the job's starting revision and saves an independent copy without switching projects or granting trust.
- **Report results.** Use `ctx.log(message)` or `print()`. The [worker](../engine/src/scripts.rs) returns up to 64 log entries of 512 characters each. The engine discards uncommitted script edits on failure, cancellation, or timeout.
- **Read live changes.** With `events.read`, use `ctx.events.read()` or poll a short-lived subscription. See [Events](events.md) for filtering, permission checks and recovery after a gap.

**Draw a read-only reference.** A script with `selection.read` and `ui.write` can mark selected notes behind the editable piano roll. Each mark uses project beats, a MIDI pitch and four RGBA bytes. The script chooses the notes and colors. The desktop shows one overlay of up to 256 marks. A new request replaces it, an empty list clears it and a new revision hides it. Marks cannot be selected or edited. Send this UI request separately from project edits and previews.

```python
def run(ctx):
    marks = [
        dict(start=n.project_start, length=n.length, midi=n.midi, rgba=[90, 150, 220, 90])
        for n in ctx.selection.notes[:256]
    ]
    ctx.actions.invoke("ui.piano_overlay", marks=marks)
```

The worker accepts up to 256 KiB of source, a 32 MiB request, and a 1 MiB response. A response can propose at most 4,096 edits and 64 deferred actions. Engine validation can impose tighter limits. The worker uses the standard library and the embedded SDK. Its isolated interpreter skips site packages and project-directory imports.

## Capture action input and tap tempo

The **TAP** button on the transport strip opens or raises the floating window without adding a sample. To record one tap, press the large **TAP** button in the window, use the bound shortcut or trigger the toolbar action. Each invokes `velto.tap_tempo` once. Closing the window clears the desktop preview and queues resets for its active tap streams. A client can measure tempo with `execute_action` without opening a window.

The desktop timestamps pointer presses and shortcut key presses on the same monotonic clock in the input frame. Each `execute_action` can carry `input` with an integer `time_us` in microseconds and a `source` of `pointer`, `keyboard` or `client`. Use a distinct `window` ID for each independent input clock, including headless clients. When a desktop snapshot is present its window must match.

A script granted `ui.read` can read `ctx.trigger.id`, `origin`, `window` and `panel`. For timestamped invocations it also gets `source`, `time_us` and an immutable `history` including the current input, oldest first. Each entry has the source, input time and `received_us` on the engine's separate clock. Compute intervals from input times alone. The clocks have different origins, so subtracting them cannot measure network latency. Without `ui.read`, the trigger contains only the action ID and origin.

The engine keeps up to nine samples per origin, window and action for the current revision, with at most 128 histories and a 30-second idle limit. Input times must increase. To measure tempo from the CLI or MCP, send the following arguments to `execute_action` once per quarter note, updating `time_us` at each press.

```json
{"id":"velto.tap_tempo","window":"pad","input":{"source":"client","time_us":1000000}}
```

The default `arguments.mode` is `tap`. The result includes `window`, `revision`, `count`, `last_time_us` and `bpm` (null until the second tap). Intervals shorter than 150 ms are rejected. A gap over three seconds starts a new sequence. The estimate averages up to eight intervals, dropping the shortest and longest once there are four, and rounds to 0.01 BPM.

Keep the ID and window. Omit `input` and send `arguments.mode` set to `status`, `reset` or `apply`. To apply, include the preview's top-level `revision` and pass `arguments.last_time_us` to guard against another tap. A conflict leaves the file unchanged. A successful application uses `set_tempo` and clears the preview.

With `ui.read` and `actions.invoke`, a script can call `ctx.actions.invoke("velto.tap_tempo")` alone. The engine uses the original trigger, even if the worker finishes later. Pass `mode="apply"` to confirm with `project.write`. Read the deferred result in the job's `tap_tempo` field.

## Automate the loop range

To match the desktop binding for **Reset loop range** (`velto.reset_loop_range`), call `set_transport` from the CLI or MCP with `{"loop_start":0,"loop_end":0}`. This resets the range to the entire project and preserves the loop switch and selection. To change the switch separately, call `loop` with `{"enabled":true}` or `{"enabled":false}`. Both commands change the session and leave project undo history unchanged.

## Automate a managed draft

For a [managed session](collaboration.md), keep `velto-cli session --manager` or `velto-cli mcp --manager` running. Call `list_sessions` and `bind_session`, then refresh the MCP tool list. Each routed project request needs `session_id`. Supply credentials and choose `workspace` only at bind time. The fixed-port example above uses a shared working copy and a trusted script manifest. The managed bridge does not expose `execute_action`.

To work separately, request `"workspace":"independent"` on that connection. Owners and Editors with direct editing rights default to `"shared"`. Contributors, Reviewers and Viewers stay isolated. Connections with the same Actor credential can choose different workspaces if authorized.

These `tools/call` parameters read the workspace status and the last saved document. Replace `SESSION` with your bound session ID.

```jsonl
{"name":"draft_status","arguments":{"session_id":"SESSION"}}
{"name":"shared_snapshot","arguments":{"session_id":"SESSION"}}
```

For the same status check in the persistent CLI, send one line.

```json
{"op":"draft_status","session_id":"SESSION"}
```

1. Check `ok` before using any reply. In the `draft_status` reply, read `workspace`, `can_save`, `behind`, `base_revision`, `shared_revision`, `revision` and `dirty` directly from `result`. Use `get` to inspect the workspace document. Send its `revision` with an edit or `transaction`. An optional `name` string identifies the batch in history.
2. Poll `sync` with your last workspace revision as `since`. Keep the previous document when `result.document` is `null` and still check `result.draft.shared_revision`. Never use the saved revision from `shared_snapshot` as the workspace revision.
3. If `behind` is true, call `sync_workspace` with the workspace `revision` and `preview: true`. Review `diff` and `changed`. Repeat at that revision with `preview: false` to merge saved changes while retaining draft edits. Use the returned `revision` for the next request.
4. Choose how to handle pending changes. On `conflict`, compare `get` with `shared_snapshot` before revising the request. On `denied`, check the current grant.

| Goal | Request with the current workspace `revision` |
| --- | --- |
| Save | Check `can_save` and review the entire workspace, including edits by other actors. `save_package` takes an optional `message` string. Direct publication requires `edit` and `save`. Owners have `save` by default and Editors need it explicitly. Verify the result with `shared_snapshot`. |
| Request review | Contributors publish through proposals. `submit_draft` with `title` returns a `proposal_id` and `version` without publishing. To update or withdraw a pending proposal, send both fields to `update_draft_proposal` or `withdraw_draft_proposal`. Only the update takes a new `title`. Reviewers should pass the inspected `version` to `resolve_proposal` for either decision. It is required after version 1. |
| Resume or discard | `keep_draft` retains the draft locally. Without a saved project ID, only the shared workspace can resume on the unchanged original file. For `discard_draft`, set `only_mine: true` to protect other editors' work. |

Before a managed `undo` or `redo` through CLI or MCP, match the intended step in `list_transactions` with `get` at the same workspace `revision`. The next step may belong to another Actor. Send that revision and the exact `status.undo_id` or `status.redo_id` as `transaction_id`. Stop if the ID is `null` or the target has changed. Undo and redo change the workspace without publishing.

With a bound [Node.js client](javascript.md), use `draftStatus()` to check the workspace and `syncWorkspace(revision, true)` to preview a merge. Pass the reviewed step ID to `undo(revision, status.undo_id)` or `redo(revision, status.redo_id)`. For earlier transactions or Git commits, see the [operation guide](guide.md).

## Use MCP

In the direct session used for the example, select notes in the desktop and invoke the exposed `user.humanize_notes` tool with `amount` and `seed`. For explicit selection, call `execute_action` with the same fields as in the PowerShell request. Follow up with `get_actions_status`. MCP exposure lets a client invoke an approved action. Installing a new script still requires the local manifest.

To check an editor draft, call the built-in `source_language` tool directly. In a direct session, use these `tools/call` parameters for the [completion example in the guide](guide.md). The tool needs no script manifest. Send the full draft each time and keep the same UTF-8 bytes when applying a suggestion locally.

```json
{"name":"source_language","arguments":{"method":"completion","source":"velto 1\nbar","version":7,"offset":11}}
```

Parse the JSON in the first text content item. Check `ok` and match `result.version` to the current draft before using `result.items`. Here the item is `{"start":8,"end":11,"text":"bars"}`. The suggestion leaves the project unchanged.

In a direct session, `undo` and `redo` require the current `revision` and accept an optional `transaction_id`. Check `result.history` for the confirmed edit and `result.status.undo_id` or `result.status.redo_id` for the next step. Desktop grid and snap changes stay in local history. The input samples in `ctx.trigger.history` are separate from both.
