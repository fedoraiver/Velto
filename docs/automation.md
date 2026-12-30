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

A job number confirms that work started. Check the final state, result, logs, and error. `base_revision` records the launch revision. On completion, `revision` reports the current project revision. To cancel a running job, send its number to `cancel_action`. On a revision conflict, read the selection and revision again before retrying. Edits update the working copy. To keep them, choose **File → Save current package** on the desktop. Stop the example engine with Ctrl+C in the first terminal.

For a script preview, pass `preview: true` to `execute_action`. The trusted script runs once. The engine validates its project edits and returns them in the completed job's `edits` without saving. Preview rejects requests for transport or UI effects. It cannot prevent effects outside the SDK. For a nonempty proposal, pass the job's `revision` and `edits` to `preview_transaction` to inspect the text, then to `transaction` to commit the exact batch. Discarding a proposal requires no undo.

## Choose what to install

Use `--actions` to specify the manifest the engine loads at startup. Opening a project does not authorize scripts inside it. Relative script paths resolve from the manifest directory. A manifest can include up to 128 user actions and must fit in 512 KiB.

| Field | Meaning |
| --- | --- |
| `id`, `name`, `description` | Use a unique `user.` ID of at most 96 ASCII letters, digits, dots, underscores, and hyphens. Name and describe the action for users. |
| `path`, `sha256` | For a Python handler, pin the exact UTF-8 source bytes with a lowercase SHA-256 digest. The engine runs the approved snapshot. |
| `edits` | For a macro, provide a nonempty list of edit commands in place of the Python handler. |
| `permissions`, `expose_to_mcp` | Request only necessary capabilities. MCP exposure defaults to false. The example requests `selection.read` and `project.write` and explicitly enables MCP. |
| `when`, `shortcut`, `category` | Set the availability condition, default shortcut, and grouping. The example uses `notesSelected` and `Ctrl+Alt+H`. |
| `inputSchema`, `panel` | Declare an object of named arguments. The example maps an integer slider to `amount` and accepts an integer `seed`. The engine checks required keys, declared types, enumerations, and numeric bounds. |
| `timeout_ms` | The default is 5,000 ms. Configured timeouts are clamped to 50–60,000 ms. |

Changing even line endings changes the script digest. Review the updated code before replacing the approved hash. To inspect the example digest in PowerShell, run the following command.

```powershell
(Get-FileHash -Algorithm SHA256 -LiteralPath .\examples\actions\humanize_notes.py).Hash.ToLowerInvariant()
```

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

For timed input, a separate action needs just `midi.write`. Call `ctx.midi.play_note(60, duration_ms=250, velocity=100, channel=1, target="selected_track", delay_ms=100)`. The engine resolves the track when it accepts the batch. Delays of 0–60,000 ms share one submission time. Alternatively supply `at_us` within the next 60 seconds on the engine's monotonic clock. Allow time for the worker to return. Durations are 1–60,000 ms. The control loop skips notes whose release time already passed.

The script returns immediately. Read `midi.notes` on the completed job for each `schedule`, `at_us` and `release_us`. A later run of the same action can call `ctx.midi.cancel(schedule)`. Stop clears pending and active timed notes. The engine reserves capacity for each release and returns `busy` when the live voice or queue budget runs out. Submit up to 64 keyboard operations, note starts or cancellations per batch. Keep these three kinds separate from one another, previews, edits and other actions. They leave project history unchanged.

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

The transport strip’s **TAP** button opens or raises the floating window without adding a sample. Each press of the large **TAP** inside, the bound shortcut or a toolbar action invokes `velto.tap_tempo` for one tap. Closing the window clears the desktop preview and queues resets for its active tap streams. A client can measure tempo with `execute_action` without opening a window.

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

To match the desktop’s **Reset loop range** binding (`velto.reset_loop_range`), call `set_transport` directly from the CLI or MCP with `{"loop_start":0,"loop_end":0}`. This resets the range to the entire project and preserves the loop switch and selection. To change the switch separately, call `loop` with `{"enabled":true}` or `{"enabled":false}`. These are session changes and take no project undo step.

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
| Save | Check `can_save` and review the entire workspace, including other actors’ edits. `save_package` takes an optional `message` string. Direct publication requires `edit` and `save`. Owners have `save` by default and Editors need it explicitly. Verify the result with `shared_snapshot`. |
| Request review | Contributors publish through proposals. `submit_draft` with `title` returns a `proposal_id` and `version` without publishing. To update or withdraw a pending proposal, send both fields to `update_draft_proposal` or `withdraw_draft_proposal`. Only the update takes a new `title`. Reviewers should pass the inspected `version` to `resolve_proposal` for either decision. It is required after version 1. |
| Resume or discard | `keep_draft` retains the draft locally. Without a saved project ID, only the shared workspace can resume on the unchanged original file. For `discard_draft`, set `only_mine: true` to protect other editors' work. |

Before a managed `undo` or `redo` through CLI or MCP, match the intended step in `list_transactions` with `get` at the same workspace `revision`. The next step may belong to another Actor. Send that revision and the exact `status.undo_id` or `status.redo_id` as `transaction_id`. Stop if the ID is `null` or the target has changed. Undo and redo change the workspace without publishing.

With a bound [Node.js client](javascript.md), use `draftStatus()` to check the workspace and `syncWorkspace(revision, true)` to preview a merge. Pass the reviewed step ID to `undo(revision, status.undo_id)` or `redo(revision, status.redo_id)`. For earlier transactions or Git commits, see the [operation guide](guide.md).

## Use MCP

In the direct session used for the example, select notes in the desktop and invoke the exposed `user.humanize_notes` tool with `amount` and `seed`. For explicit selection, call `execute_action` with the same fields as in the PowerShell request. Follow up with `get_actions_status`. MCP exposure lets a client invoke an approved action. Installing a new script still requires the local manifest.

To check an editor draft, call the built-in `source_language` tool directly. In a direct session, use these `tools/call` parameters for the [guide’s completion example](guide.md). The tool needs no script manifest. Send the full draft each time and keep the same UTF-8 bytes when applying a suggestion locally.

```json
{"name":"source_language","arguments":{"method":"completion","source":"velto 1\nbar","version":7,"offset":11}}
```

Parse the JSON in the first text content item. Check `ok` and match `result.version` to the current draft before using `result.items`. Here the item is `{"start":8,"end":11,"text":"bars"}`. The suggestion leaves the project unchanged.

In a direct session, `undo` and `redo` require the current `revision` and accept an optional `transaction_id`. Check `result.history` for the confirmed edit and `result.status.undo_id` or `result.status.redo_id` for the next step. Desktop grid and snap changes stay in local history. The input samples in `ctx.trigger.history` are separate from both.
