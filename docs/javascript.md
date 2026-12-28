# Velto for Node.js

English | [中文](javascript.zh.md)

The [JavaScript client](../tools/velto-js/index.mjs) uses Node.js 22.13 or later and its built-in WebSocket. Import the module directly. It needs no npm packages, CLI or GUI. The adjacent [TypeScript declarations](../tools/velto-js/index.d.mts) describe request options, projected fields and results.

## Preview an edit on a copy

From the repository root in PowerShell, build the engine and use a temporary project and settings file. Choose an unused port. Keep this terminal open.

```powershell
cargo build -p velto-engine --locked
$demo = Join-Path $env:TEMP "velto-js-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination "$demo.velto"
.\target\debug\velto-engine.exe "$demo.velto" --settings "$demo.json" --port 47352
```

In a second terminal at the repository root, pass the same port and a velocity from 1 to 127. The [example](../examples/javascript/preview.mjs) prints the first note's original values, requested velocity, revision and whether the text would change. It leaves the file and undo history untouched. Stop the engine with Ctrl+C when finished.

```powershell
node .\examples\javascript\preview.mjs 47352 96
```

## Connection and trust

Run only trusted Node.js code. It runs independently under your account and connects to `ws://127.0.0.1:47351/v1` by default. A local client can access the shared session, including project writes, history and installed actions. The engine has no per-client login. Keep the endpoint local. It rejects browser connections with an `Origin` header.

The [Python worker](automation.md) receives a permission-filtered snapshot and returns proposed edits to the engine. Its interpreter still has operating system access. The Node.js client calls the live engine directly, outside those worker permissions. It cannot install a handler or submit code to run. A script action requires a locally approved manifest at engine startup and Python 3.10 or later. `origin` labels events and is not proof of identity.

Run this snippet as a `.mjs` file at the repository root. Check `document.file` and `document.error` before editing. Subsequent snippets use the same `client` inside the `try` block.

```js
import { connect } from "./tools/velto-js/index.mjs";
import { previewNote } from "./examples/javascript/preview.mjs";

const client = await connect({ port: 47352, timeoutMs: 8000 });
try {
  const { document } = await client.get();
  console.log(document.file, document.error);
  console.log((await client.listCapabilities()).limits);
} finally {
  client.close();
}
```

Calls return the engine's `result`. A rejected operation throws `VeltoError` with `code`, `message` and, when supplied, `revision`. Concurrent calls run in order on one socket. The default eight-second timeout covers opening and each in-flight request separately. The engine can close an idle socket after 30 seconds. A timeout, disconnect or malformed reply stops the queue. Reconnect and read the state before repeating a write whose outcome is unknown. The client never retries it automatically.

## Query, preview and undo

`query` supports `tracks`, `clips`, `patterns`, `notes`, `nodes`, `parameters`, `automation` and MCP-exposed `actions`. Use `filter` for exact matches, `fields` for columns and `offset` with `limit` (1–500) for paging. Restart a project query if its revision changes between pages. `getContext` always returns the revision. Supply `selection` explicitly without a window.

Use `client.getParameter(address, beat)` to read the curve value at a project beat. Omit `beat` for the base value. Include `set_parameter` and `edit_automation` in the same batch to preview and commit them together.

Use `client.convertTime({ bar: 2, beat_in_bar: 3 })` for a one-based bar and beat. You can instead pass a zero-based `beat`, `seconds` or `frame`. Supply `sample_rate` for frame conversion. The result includes quarter notes, tempo and meter at that position. A single `edit_time_map` transaction can change both tempo and meter. Read `project.time_map` from the preview before committing. The `midi_ports` field of `client.get()` lists locally approved ports and their connections.

```js
const page = await client.query("notes", { limit: 1 });
const [note] = page.items;
if (!note) throw new Error("No notes");
const selection = { track: note.track, clip: note.clip, note_ids: [note.id] };
const context = await client.getContext({ fields: ["selection", "events"], selection });
if (context.revision !== page.revision) throw new Error("Refresh the selection");
console.log(context.selection.notes, context.events.cursor);
```

Use `clip` for the selected clip's ID within its track and `clip_uid` for its stable placement ID across tracks. A note's `id` identifies one occurrence. Its `source_id` identifies the shared pattern event. Instance edits use offsets in beats within the clip. Pattern edits use the original pattern's beats and pitches. See the [operation guide](guide.md) for edit fields and scopes.

The following example **writes to the copy and immediately undoes the batch**. `previewNote` calls `previewTransaction` and returns its proposed `source` and `project` in `preview`. Commit the same ordered edits with the preview's revision. Only the outer request takes a revision. A changed batch adds one shared undo step. Skip undo for an unchanged batch to avoid undoing an earlier edit.

```js
const { edits, preview } = await previewNote(client, 96);
if (preview.changed) {
  const saved = await client.transaction(preview.revision, edits);
  if (saved.changed) await client.undo(saved.revision);
}
```

`redo` takes the revision returned by `undo`. On `conflict`, fetch the current document and IDs, reconcile the change and preview again.

Use `listPluginDevices()` to inspect [offline devices and retained presets](plugin-history.md). Pass its revision and one change to `editPluginDevice(revision, change)`. To preview, use a single `edit_plugin_device` entry in `previewTransaction`. Supply `new_instance` for a stable ID across preview and commit. None of these calls loads a plugin or opens an editor.

## Discover actions and follow jobs

`listActions()` returns the local catalog, including actions kept private from MCP. Inspect `error` for manifest failures and `describeAction(id)` for `inputSchema`, `when` and permissions. Built-ins and macros return their result directly. For a script, pass `{ arguments, selection, revision }` as the second argument using the revision from the selection query. The default invocation origin is `node`.

Use `preview: true` when invoking an edit script to inspect the completed job’s `edits` and `base_revision`. For cross-track selections, supply `tracks`, `clip_uids` and a `range` with `start` and `end` in project beats. To follow the job in [events](events.md), match `change_id`. An Action event uses its ID as `origin` and the client label as `source`.

```js
const { actions, error } = await client.listActions();
if (error) throw new Error(error);
const info = await client.describeAction("velto.status");
console.log(actions.length, info.inputSchema);

async function runAction(id, options) {
  const result = await client.executeAction(id, options);
  if (result.job === undefined) return result;
  return client.waitForAction(result.job);
}
console.log(await runAction(info.id));
```

`getActionsStatus()` lists recent tasks. Pass a job number to filter. `waitForAction(job)` polls until `completed`, `failed` or `cancelled`. Inspect the returned state even when the call succeeds. `cancelAction(job)` discards pending script edits and fails if the job already finished. Closing a socket does not cancel a job.

## Read and release events

Poll `getChanges({ since: cursor, topics })` and keep the returned `cursor`, or use a subscription with its own cursor. The engine retains 512 events. On `truncated`, refresh the affected state. On `rate_limited`, wait before polling again. Subscriptions persist beyond the socket, so release them before closing.

```js
const { subscription } = await client.subscribeEvents({ topics: ["action"] });
try {
  await client.executeAction("velto.status");
  const changes = await client.getChanges({ subscription });
  if (changes.truncated) await client.getActionsStatus();
  else console.log(changes.events);
} finally {
  await client.unsubscribeEvents(subscription);
}
```

## Verify the client

After building the engine, run the [connection tests](../tools/velto-js/client.test.mjs) and [headless tests](../tools/velto-js/engine.test.mjs) from the repository root. The latter use temporary project copies, settings and unused loopback ports. Only the job test needs Python on `PATH`. With TypeScript available, check the [type examples](../tools/velto-js/types.test.mts) using `tsc --strict --noEmit --module nodenext tools/velto-js/types.test.mts`.

```powershell
node --test tools/velto-js/client.test.mjs tools/velto-js/engine.test.mjs
```
