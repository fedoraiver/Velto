# Velto for Node.js

English | [中文](javascript.zh.md)

The [JavaScript client](../tools/velto-js/index.mjs) uses Node.js 22.13 or later and its built-in WebSocket. Import the module directly. It needs no npm packages, CLI or GUI. The adjacent [TypeScript declarations](../tools/velto-js/index.d.mts) describe request options, projected fields and results.

## Preview an edit on a copy

From the repository root in PowerShell, build the engine and copy the factory package to a temporary path. Use separate settings and an unused port. Keep this terminal open.

```powershell
cargo build -p velto-engine --locked
$demo = Join-Path $env:TEMP "velto-js-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\assets\templates\Sketch.veltopack -Destination "$demo.veltopack"
.\target\debug\velto-engine.exe "$demo.veltopack" --settings "$demo.json" --port 47352
```

In a second terminal at the repository root, pass the same port and a velocity from 1 to 127. The [example](../examples/javascript/preview.mjs) prints the first note's original values, requested velocity, revision and whether the text would change. It leaves the file and undo history untouched. Stop the engine with Ctrl+C when finished.

```powershell
node .\examples\javascript\preview.mjs 47352 96
```

## Connection and trust

Run only trusted Node.js code. It runs under your account. Keep the engine endpoint local. The engine rejects browser connections with an `Origin` header.

### Join a managed project

On Windows x64, use the launcher to deploy `target/use` and open a [managed session](collaboration.md). In a `.mjs` file at the repository root, replace `SESSION` and `Review.veltopack` with the verified session ID and outer package path. On the same socket, `connect` first calls `describe` to verify the session ID and supplied path, then sends `bind_session`. A mismatch stops the connection before it sends a credential.

```js
import { connect, createManager } from "./tools/velto-js/index.mjs";
import { resolve } from "node:path";

const manager = createManager({ managerPath: resolve("target/use/velto-manager.exe") });
const { sessions } = await manager.listSessions();
const row = sessions.find(s => s.session_id === "SESSION" && s.project === resolve("Review.veltopack"));
if (!row) throw new Error("Session unavailable");
const actor = "Arrangement review";
const reader = await connect({ ...row, actor });
try {
  const { actor_id, client_id } = reader.binding;
  const { participants } = await reader.listParticipants();
  const me = participants.find(p => p.client_id === client_id);
  if (!me) throw new Error("Connection unavailable");
  console.log(actor_id, client_id, me.role, me.tracks, me.capabilities);
} finally {
  reader.close();
}
```

`actor` is a display name. Omitting `credential` creates a new `viewer` identity even if the name matches an existing participant. To keep that identity, save `reader.binding.credential` in a private credential store for this project before closing. Never log, broadcast or write the secret to the project. It consists of 64 random lowercase hexadecimal digits. The property is non-enumerable, so object spread and JSON serialization omit it.

`reader.close()` closes only this connection. To reconnect, verify the current session row and call `connect({ ...row, actor, credential })` with the saved secret. The engine verifies it again. A successful reconnect keeps the stable `actor_id`, assigns a new string `client_id` and omits the secret from the reply. An invalid or revoked credential fails the bind.

`reader.binding` describes the initial grant. For current access, match `client_id` in `(await reader.listParticipants()).participants`. The list includes verified desktop connections. While connected, pick a target row and call `reader.followSelection(true, target.client_id)` to follow its selection. Use `reader.followSelection(true)` for the verified desktop or `reader.followSelection(false)` to stop. Check `following` and `following_client_id` on your row.

### Choose a workspace and compare saved changes

Pass `workspace: "shared"` or `workspace: "independent"` to `connect` for each managed connection. Omit it to let the engine choose. Owners and Editors with direct editing rights default to `"shared"`. Contributors, Reviewers and Viewers stay isolated. Two connections with the same credential can choose different workspaces if authorized. Each `client_id` starts with its own selection. Following a selection leaves the workspace unchanged.

Check `draftStatus()` after binding or a grant change. It returns `workspace`, `can_save`, `revision`, `dirty`, `base_revision`, `shared_revision` and `behind` at the top level. Use the **workspace revision** for edits, undo, review and saves. Read `get()` for the current document and `sharedSnapshot()` for the last saved one. Even when `sync(revision)` returns `document: null`, check `draft.shared_revision` for a newer save.

If `behind` is true, the latest save has advanced beyond `base_revision`. Call `syncWorkspace(revision, true)` and review `diff` and `changed`. Repeat with `syncWorkspace(revision, false)` at the reviewed revision to merge saved changes while retaining draft edits. Use the returned `revision` for the next operation.

- `keepDraft(revision)` retains unpublished changes locally. Reopen the same package and reconnect with the same identity and workspace. Independent drafts require a saved project ID to resume. Without one, you can resume the shared workspace only on the unchanged original package. The [history limits](studio.md) determine how much undo and redo history carries over.
- `discardDraft(revision)` discards pending changes in the workspace and reloads the latest save. Check with everyone using that workspace first. Other workspaces keep their drafts.

### Grant access and review edits

With global `manage`, call `client.setParticipant(actorId, role, tracks, capabilities)` using the stable `actor_id`. A Contributor requires at least one existing track. Other roles span the project when `tracks` is omitted or `[]`. Omitting `capabilities` selects the role defaults. An explicit list replaces the defaults. Include every capability to keep. You can grant only capabilities you hold. `[]` removes all capabilities.

| Role | Default capabilities |
| --- | --- |
| `owner` | `edit`, `save`, `structure`, `propose`, `review`, `manage`, `files`, `plugins`, `devices`, `transport`, `undo` |
| `editor` | `edit`, `structure`, `propose`, `review`, `undo` |
| `contributor` | `edit`, `propose`, `undo` |
| `reviewer` | `propose`, `review` |
| `viewer` | Read only |
| `revoked` | No project access |

For example, `await client.setParticipant(actorId, "contributor", ["keys"], ["propose"])` allows proposals on `keys` without direct edits. The engine rechecks capabilities and track scope for direct and nested operations. File, plugin, device and transport operations still require the applicable local grants, separate approvals, device ownership or private control channel.

Use `transaction(revision, edits, name)` to give a batch an optional name. To preview a merge, call `mergeTransaction(revision, edits, { preview: true })`. Repeat with `{ base: preview.base }`, keeping the same revision and edits. Both kinds of edits stay in the workspace until publication.

**Save the workspace.** Direct publication requires `edit` and `save`. Owners have `save` by default. To give an Editor save access alongside the default capabilities, pass `["edit", "structure", "propose", "review", "undo", "save"]`. Check `can_save` and review the entire workspace before calling `savePackage(revision, message)`. Saving changes creates a Git commit with an optional message and preserves undo and redo. The commit can include edits by other actors. The engine rechecks permissions and merges independent changes. On `conflict`, compare `get()` with `sharedSnapshot()` and check for external replacement of the package before retrying.

**Submit for review.** Contributors publish through proposals. With `propose`, call `submitDraft(revision, title)` to capture a fixed text diff. Later edits stay out of that version. Draft proposals cannot include private resources or change media references. To propose a list of edits from a clean view of the latest save, use `proposeTransaction(revision, edits, title)`.

- As the author, pass the `proposal_id` and current `version` of the pending proposal to `updateDraftProposal(revision, proposalId, version, title)` or `withdrawDraftProposal(revision, proposalId, version)`. Updating captures a new version from the current draft.
- With `review`, inspect `diff`, `stale`, `can_accept` and `can_reject` in `listProposals()`. For `kind: "draft"` the `edits` array is empty. Call `resolveProposal(revision, proposalId, accept, version)` with your workspace revision and the version you reviewed. You may omit `version` only for version 1 of a draft proposal, whether accepting or rejecting it. Acceptance rechecks both grants and publishes only the reviewed changes. Rejection leaves the package unchanged.

### Undo a workspace step or reverse an earlier change

Undo and redo require `edit`, `undo` and access to the affected scope. Inspect `{ revision, transactions }` from `listTransactions()`. Each row has a numeric `id`, `actor_id`, `name` and `applied` flag. Undo follows workspace order across actors. Pass the reviewed revision and step ID to this helper.

```js
async function undoReviewed(client, revision, transactionId) {
  const view = await client.get();
  if (view.revision !== revision || view.status.undo_id === null ||
      view.status.undo_id !== transactionId) {
    throw new Error("Review the current workspace history");
  }
  return client.undo(view.revision, view.status.undo_id);
}
```

A managed Node.js client must supply the matching `status.undo_id` or `status.redo_id` from the same revision. For redo, read a fresh `{ revision, status }`, check the target and call `client.redo(revision, status.redo_id)`. Stop if the ID is `null` or the target changed. The protocol uses unsigned 64-bit integers for these IDs and proposal versions. The SDK accepts only nonnegative safe integers. The separate `listChanges()` API returns string IDs for `undoChange(revision, { transaction_id })`. Check `objects`, `can_undo` and `blocked_reason` before undoing an eligible change of your own.

- To reverse an applied step, preview `revertTransaction(revision, transactionId, true)`. For a saved version, inspect `commits` from `listCommits()`. Check `message`, `author`, `committer` and `tags`, then use the string `id` in `revertCommit(revision, commit, true)`. One commit can include transactions by several actors.
- Both previews return `revision`, `diff`, `changed` and `conflicts`. Compare `current` and `original` for each conflict. Use the optional fourth argument `resolutions` to map each conflict ID (`id`) to `"current"`, `"original"` or `{ manual: "replacement text" }`. For `project:source` the choice covers the whole source. Preview again with those choices. Once the diff is correct and conflicts are clear, repeat with `false` at the same revision. A change adds one draft transaction. Save separately to publish it.
- With the appropriate access, `setSnapshotTag(name, commit)` creates a new tag and `setSnapshotTag(name, null)` deletes it. To replace the workspace with a whole saved version, preserve pending work and review `restoreSnapshot(revision, commit, true)` before repeating with `false`. See the [operation guide](guide.md) for backup and recovery options.

### Create a managed project without a desktop

Reuse the imports and `manager` declaration above. Pass an unused absolute `.veltopack` path in a writable folder and your own function for saving the secret privately. **This function creates a package and commits a tempo of 108 BPM.** With `create: true`, an existing destination fails. Only an explicit `claim_owner: true` on successful headless creation returns the Owner credential. Pass it explicitly to `connect`. Reopening the package or reusing the session cannot recover it.

```js
async function createSong(project, saveCredential) {
  const created = await manager.openSession({
    project, desktop: false, create: true, claim_owner: true,
  });
  if (!created.credential) throw new Error("No owner credential");
  await saveCredential(created.project, created.credential);
  const owner = await connect({
    ...created, actor: "Composer", credential: created.credential, workspace: "independent",
  });
  try {
    const { revision, workspace } = await owner.draftStatus();
    if (workspace !== "independent") throw new Error("Check workspace");
    const edit = await owner.transaction(revision, [{ op: "set_tempo", tempo: 108 }], "Set tempo");
    const draft = await owner.draftStatus();
    if (!draft.can_save || draft.revision !== edit.revision) throw new Error("Review draft and save access");
    await owner.savePackage(edit.revision, "Start at 108 BPM");
  } finally {
    owner.close();
  }
}
```

To keep the independent draft locally without publishing, replace the save call with `await owner.keepDraft(edit.revision)`. Closing the connection leaves the session running. To open the desktop for an existing package, call `manager.openSession({ project, desktop: true })` with its absolute path. Check which workspace the desktop uses before sharing edits.

### Connect to an ordinary session

The remaining examples use an ordinary fixed-port session. The default endpoint is `ws://127.0.0.1:47351/v1`. There is no per-client login. Local clients share the same single-user workspace, selection, history and installed actions.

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

On an ordinary connection, `get()` always includes `build` and `midi_ports`. The latter lists locally approved ports and their connections and includes `desktop`, `auto_connect` and `remembered`. Every job in `status.exports` includes `tail_frames`, `format` and `bit_depth`. See [export formats](export-formats.md) for wire values and sample rates. Lossy formats report `16` regardless of bitrate. Wait for `completed` to confirm publication. For a managed participant, `get()` includes `build`, `session_id`, `revision`, `document`, `status`, `cursor`, `draft` and `package.dirty`. Both `package.dirty` and `draft.dirty` indicate whether the workspace has unpublished changes.

Calls return the engine's `result`. A rejected operation throws `VeltoError` with `code`, `message` and, when supplied, `revision`. Concurrent calls run in order on one socket. The default eight-second timeout covers opening and each in-flight request separately. Only ordinary connections retain the 30-second idle read timeout after setup. A timeout, disconnect or malformed reply stops the queue. Reconnect and read the state before repeating a write whose outcome is unknown. The client never retries it automatically.

## Query, preview and undo

Read `(await client.listCapabilities()).query` for available entities, including `media`, `clips`, `parameters`, `automation` and shared curves. The `actions` query lists only actions exposed to MCP. Use `filter` for exact matches and `fields` for columns. For paging, pass `offset` and a `limit` of 1 to 500. Restart a project query if its revision changes between pages. `getContext` always returns the revision. If you omit the window, supply `selection` explicitly.

Request `getContext({ fields: ["graph"] })` to inspect routing. A non-null `graph` always includes `channel_levels`, which groups independent channel node IDs by dependency level.

Use `client.getParameter(address, beat)` to read the curve value at a project beat. Omit `beat` for the base value. Include `set_parameter` and `edit_automation` in the same batch to preview and commit them together.

Use `client.convertTime({ bar: 2, beat_in_bar: 3 })` for a one-based bar and beat. You can instead pass a zero-based `beat`, `seconds` or `frame`. Supply `sample_rate` for frame conversion. The result includes quarter notes, tempo and meter at that position. A single `edit_time_map` transaction can change both tempo and meter. Read `project.time_map` from the preview before committing.

Use `client.editTimeMap(revision, options)` to set the initial signature and a change in one undo step. On a project with at least three bars and no change at bar 3, try the following. The groups in the first two bars start on beats 1, 3 and 5. The independent accents fall on 1, 4 and 6. From bar 3, accents follow the two groups of three.

```js
const { revision } = await client.get();
await client.editTimeMap(revision, {
  initial_meter: { meter: [7, 8], groups: [2, 2, 3], accents: [3, 2, 2] },
  changes: [{ action: "add", id: "compound", bar: 3, meter: [6, 8], groups: [3, 3] }],
});
const { groups, accents } = await client.convertTime({ bar: 3 });
```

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
  if (saved.changed) {
    const id = saved.status.undo_id;
    if (id === null) throw new Error("The edit was applied but no undo step is available");
    await client.undo(saved.revision, id);
  }
}
```

In this direct session the transaction ID is optional. `redo` takes the revision returned by `undo`. On `conflict`, fetch the current document and IDs, reconcile the change and preview again.

For read-only draft checks, call `client.sourceLanguage({ method: "initialize" })` to read the limits. Send the full `source` string and your draft `version` with `open`, `change` or `diagnostics`. Discard replies for older versions. For `completion` or `hover`, add an `offset` in UTF-8 bytes. For example, use `Buffer.byteLength(source.slice(0, cursor), "utf8")` for a JavaScript cursor index at a character boundary. The engine returns half-open byte ranges and counts lines from 1. These calls do not open files or change the project.

Successful `undo`, `redo` and `undoChange` replies include `history.id`, `history.redo` and `history.edit`. Use the recorded operation and up to four sample targets for a message. The project stack exposes `status.undo_id` and `status.redo_id`, each null when its stack is empty. Desktop grid and time snap steps stay local to that desktop.

Use `await client.listPlugins()` to read the [plug-in catalog](plugin-discovery.md). The JavaScript client cannot start or cancel a native scan. While `busy` is true, the module list is empty. Poll until idle, then check `discovered` and the catalog's `error`. For each module, read `module.scan?.outcome` for the latest native result. Older records can have a null `stage`, `elapsed_ms`, `limit_ms` or `declared_io`. Use `module.scan?.declared_io?.inputs ?? null` to preserve zero input channels. If `module.error` is set, its classes are for display only.

Use `listPluginDevices()` to inspect [offline devices and retained presets](plugin-history.md). Pass its revision and one change to `editPluginDevice(revision, change)`. To preview, use a single `edit_plugin_device` entry in `previewTransaction`. Supply `new_instance` for a stable ID across preview and commit. None of these calls loads a plugin or opens an editor. For a Windows x64 VST2 device, use `format: "vst2"` and pass the eight-digit hexadecimal `class_id` from discovery. A VST2 parameter address ends in `vst2_` followed by its decimal index. Use `editPluginDevice(revision, {action: "annotate", instance})` to save the matched catalog name beside an existing device. Browsing the source leaves the file untouched.

Call `listPluginHosts()` to read [host status](plugin-host.md). Check `busy` and `error` during startup. Each running group in `hosts` lists instance details, while each group in `failed` lists instance IDs and a `dry` or `silence` fallback. Inspect `inactive` for enabled devices without a worker. Running instances report `tail_frames`, `parameters` with normalized startup values and `state_history`. Only `notified_gestures` supports saving verified native gestures. If `can_save_state` is true, the desktop Inspector or local CLI can save one snapshot of changes that lack gesture notifications. Request a launch in the desktop Inspector or local CLI. The JavaScript client has no host or native editor controls.

Check `(await client.listPluginHosts()).formats.vst2` for host availability. The capability catalog always includes `plugin_hosts.formats.vst2` and `plugin_parameters.vst2_automation`, even when the host is unavailable.

For offline parameters, use `query("parameters", { filter: { instance_id: "fx" } })`. Check each row's `type`, `writable` and constraints before editing. Use its `plugin:<instance>:<key>` address with `getParameter` or `setParameter` without a beat. A curve value contains ordered `{ id, x, y }` points.

For an explicitly bound [host adapter](adapters.md), filter on `value_source: "host_controller"` to read mapped controls. Check `plugin_version`, `generation` and `normalized_value` and query again after a host restart. Mapped controls need verified state history for writes.

## Record takes and read media pages

Use one connected client for the life of a take. Read `client.get()` for the current project ID, revision and selected input. Start with `client.midiRecording({ action: "start", project_id, revision, targets, count_in_beats: 2, follow_transport: true })` to follow the shared playhead. Each target names a track and its placement UID. Omit `beat` and timestamps in this mode. For an independent clock, supply `beat` and omit `follow_transport`. Send live messages through `midiInput`. Live input can sound or control an approved output.

Check `midiRecording({ action: "status" })` for `active`. While active, `waiting` means playback has not started or is paused. Check `count_in_remaining` before playing. When `ready` is true, save with `{ action: "stop", project_id, revision, take_id }` using the original revision, or discard with `{ action: "cancel", take_id }`. For a batch without live input, use [MIDI commit](midi-recording.md) with an optional half-open `loop_range` in beats. Both total and event microseconds include the count-in.

For [audio takes](devices.md), first check `audioRecording({ action: "status" })` and the local input grants. Explicitly arm the selected input with `setAudioInput({ armed: true, input, track })`. Supply `{ action: "start", project_id, revision, input, track, beat, count_in_beats }` to `audioRecording`. The count-in is 0 to 32 beats for both kinds of take. Use the returned string `take_id` with `stop` and the original revision, or use `cancel` with just the ID. Disarm with `setAudioInput({ armed: false })` when finished.

Use `readMediaPeaks(revision, { clip_uid, start, end, columns, media_generation })` to read a visible interval in project beats. Take both guards from the same `get()`. Keep them and the interval fixed while passing each non-null `next_offset` as `offset`. A page contains up to 1,024 signed minimum/maximum pairs. On conflict, discard earlier pages and refresh both guards. Unprepared media returns an empty page with `prepared: false`. Reading never loads a file.

## Import a shared curve

Pass inline text, a permitted file path or numeric pairs to `previewCurveImport`. For [PNG outlines](curve-io.md), supply `input: { format: "png", path: "profile.png" }` and optionally set `options.png` to select an alpha threshold, RGB color, tolerance or the largest contour. PNG is file input only. Project time uses beats. The following example maps the same shape to two controllers on the `keys` track of a Sketch copy. It only previews the changes.

```js
const plan = await client.previewCurveImport({
  input: { format: "points", points: [[0, 0], [1, 1]] },
  options: { start: 0, length: 4 },
  targets: [
    { target: "midi:keys:1:cc:1", from: 20, to: 110 },
    { target: "midi:keys:1:cc:11", from: 45, to: 125 },
  ],
});
const edits = [{ op: "edit_curves", changes: plan.changes }];
const preview = await client.previewTransaction(plan.revision, edits);
```

After reviewing the preview, use `client.transaction(plan.revision, edits)` to commit one undo step. If another edit intervenes, repeat the import preview with the new state. Use `exportCurve({ source: plan.paths[0].source, format: "preset" })` to get reusable text without committing. Supplying a path writes a separate file outside project history.

Use `previewCurveTransform` for [quantization, resampling or staircase previews](curve-io.md). Query `curve_presets` to list saved [transform chains](curve-links.md). For one occurrence, send both `beat` and `note_id` to `sampleCurve` for expression or only `note_id` for velocity. To add just the control events from a MIDI file to an existing track, call `importMidiControls(revision, path, track, { channel: 1, beat: 0 })`. This commits immediately and leaves notes and the tempo map intact.

## Edit shared media without changing the file

Undoing an import leaves its ID in the resource pool. Use `client.query("resources", { filter: { id: "media:take" } })` to inspect references and retained versions. To restore a source, pass the returned revision and ID to `client.reuseResource(revision, id, { version })`. Add `track` and `start` in project beats to place it in the same edit. Use `client.protectResource(revision, id, true)` to exclude the resource from manual cleanup. A change to protection advances the revision independently of project undo.

For media, match `recording_version` against `media_versions[].version` to find the original take and its declared frame bounds after relinking. The `recording` flag describes the current version only. For plug-ins, `listPluginDevices()` returns `preset` and `preset_version` for placed and unplaced instances. A device with no saved state has neither value. These references confer no file or plug-in permissions.

Start a fresh engine as above, using `.\examples\Media.veltopack` as the source of the temporary copy. In [Media](../examples/Media.veltopack), two tracks each have a clip called `take` that references `voice`. The package includes a silent WAV placeholder at `Media/voice.wav`. Run the [media example](../examples/javascript/media.mjs) in the second terminal. Each command previews one transaction without modifying the project.

```powershell
node .\examples\javascript\media.mjs 47352 trim
node .\examples\javascript\media.mjs 47352 split
node .\examples\javascript\media.mjs 47352 trim-fade
node .\examples\javascript\media.mjs 47352 split-gain
node .\examples\javascript\media.mjs 47352 warp
```

- `trim` intersects each selected media clip with project beats [1, 7), ignoring MIDI. `trim-fade` also sets a 0.05-second fade at both ends of each trimmed clip.
- `split` cuts `lead:take` at beat 4 and copies its left side to beat 12. The left side keeps its UID. The right side and copy get separate UIDs and share the source. `split-gain` sets only the copy to −6 dB.
- `warp` sets a six-second output span for the four-second take, requests a pitch shift of −3 semitones and anchors the source midpoint to project beat 5. Running `previewWarp` again on a committed result updates the `midpoint` ID.
- The processing variants check the engine's `describe()` catalog first. If a field is missing, they stop before preview. Inspect `tools` for operation names and `inputSchema.properties` for supported fields.

Use `client.convertTime({ clip: "lead:take", beat: 5 })` on the saved project to read `local_seconds`, absolute `source_seconds` and `source_frame` (null in this example without declared frames). In `WarpPoint` and `WarpEdit`, `source_seconds` is a distance from the playback start. For absolute coordinates use `beat` and `source_frame` in `warp_edit`. See [pitch, stretch and warp](guide.md) for ranges and edit conflicts.

Keep the project ID with each source `id` and placement `uid`. Persist a temporary project ID before saving references across sessions. Query `media` for the declared `duration_seconds` (possibly null). Use `sample_rate` and `frames` when declared and returned. The rate passed to `convertTime` only controls frame conversion. `checkMedia` checks file availability without decoding the file. Omit the ID to check every reference. Call it outside transactions.

```js
const { revision, items: [source] } = await client.query("media", { filter: { id: "voice" } });
if (!source) throw new Error("Missing voice reference");
const uses = await client.query("clips", { filter: { media_id: source.id } });
if (uses.revision !== revision) throw new Error("Refresh the references");
console.log(source, uses.items, await client.checkMedia(revision, source.id));
```

Check `describe()` for `prepare_media` before using `client.prepareMedia(revision, options)`. Managing media generated inside the package needs no CLI directory grant. For external originals, authorize their directory with `--media-dir` on the engine or `-MediaDir` on the launcher. Only request a load after reviewing the source. Pass its exact `path` from the query, optionally with a lowercase SHA-256 `fingerprint`. The example WAV contains 12 seconds of silence.

```js
async function prepareReviewedSource(client, revision, { id, path }, fingerprint) {
  const { tools } = await client.describe();
  if (!tools.some(tool => tool.name === "prepare_media")) {
    throw new Error("Media preparation unavailable");
  }
  return client.prepareMedia(revision, { action: "load", id, path, fingerprint });
}
```

The reply includes `revision`, `id`, `prepared` and optionally `frames`, `sample_rate` and `fingerprint`. Release a source with `client.prepareMedia(revision, { action: "unload", id: source.id })`. These session operations stay outside transactions and undo history. Read `prepared` on the `media` query row. Another client can change it without advancing the revision. Use `editMedia(revision, { action: "relink", id: source.id, path })` to change the saved path for all uses, then query again.

Full `media` rows always include the boolean `prepared`. Full `clips` rows always include `source_frames`, `output_seconds` and `unsupported_processing`. All three are `null` for MIDI. For media, `source_frames` gives the half-open interval `[start, end)` or `null` without declared frame bounds. `output_seconds` gives the duration after stretching. If you use `fields`, request the columns you need.

Native media supports [independent pitch, time stretch and Warp](media-stretch.md). In `client.query("clips")`, a valid media clip returns `unsupported_processing: []`. Check `prepared` on the source returned by `client.query("media")`. ARA bindings retain their own restrictions even when bypassed.

In the response to `client.query("tracks")`, read `items[].versions` for the active [version](track-versions.md) and `items[].midi_channel` for the track channel. An implicit `main` version gives an empty list. To sample a [note expression curve](note-expression.md), supply its `address`, `beat` and `note_id`. A [macro](parameter-macros.md) at `macro:<id>` takes a base value in `0..1` without `beat` or `record_at`. Keep macro edits in single-operation transactions.

In clip rows `media` and `media_id` are null for MIDI and `pattern` is null for media. In `get()` and preview projects the corresponding fields are omitted. Read `clip.media.source`, `offset_seconds` and `duration_seconds` for the source interval. Pass `track` and `clip: uid` to edit a placement. For example, `slip` takes an absolute source offset and preserves the timeline span. When the source declares frame bounds, you can use `offset_frames` or `duration_frames` in place of the corresponding seconds. Envelope points use clip-local seconds and dB.

Subscribe to `media` for source changes and `clip` for placement changes. The `media` event omits paths and requires `project.read` in a worker. Requery after changes, since events can list only a sample of IDs.

The following snippet **writes to the copy and undoes the batch**. To use a window selection, read `getContext({ window, fields: ["selection"] })` and keep the resolved clip UIDs and range with their revision.

```js
const { previewTrim } = await import("./examples/javascript/media.mjs");
const selection = { tracks: ["lead", "double"], range: { start: 1, end: 7 } };
const { subscription } = await client.subscribeEvents({ topics: ["media", "clip"] });
try {
  const { edits, preview } = await previewTrim(client, selection, 0.05);
  if (preview.changed) {
    const saved = await client.transaction(preview.revision, edits);
    if (saved.changed) {
      const id = saved.status.undo_id;
      if (id === null) throw new Error("The edit was applied but no undo step is available");
      await client.undo(saved.revision, id);
    }
  }
  console.log(await client.getChanges({ subscription }));
} finally {
  await client.unsubscribeEvents(subscription);
}
```

`editMedia(revision, options)`, `editClip(revision, options)` and `setParameter(revision, address, value, recordAt?)` write immediately. For a single undo step, put `edit_media`, `edit_clip` and `set_parameter` in the same `edits` array. A batch can add a source and place it by `media_id`. Discover addresses with `query("parameters")` and read them with `getParameter`. For clip gain, use `clip:<uid>:gain_db`. Check `writable` and `automatable` before writing. Use `record_at` or `edit_automation` for gain points in project beats. To import an authorized external file, use direct `editMedia` with `action: "add"` and optionally `placement: { track: "keys", start: 4 }`. Batches only reference existing package members.

Filter `parameters` or `automation` by `{ clip: uid }`. For a fade shape, pass one of the values in the parameter's `choices` to `setParameter`. For `envelope`, pass the ordered array of points or `[]` to clear it. A point outside the trimmed span keeps its local `seconds` and has a null project `beat`. See the [operation guide](guide.md) for crossfades and shared curve targets.

Direct calls use the permissions of the local session. A registered Python worker needs `project.read` for sources, `selection.read` for selection and `project.write` for edits. Invoking `velto.check_media` requires `media.read`, `project.read` and `actions.invoke`. Read `media.items` in the completed job. Neither the SDK nor MCP accepts JavaScript to run in the engine.

For a [consolidation](guide.md), first prepare the sources and check that each selected media clip fits entirely inside the beat range on one track. Submit the job separately. Use the returned ID to find the job in a later `(await client.get()).status.exports`. Check both `state` and `consolidation.committed_revision` before reading `consolidation.clip_uid`. A completed WAV can have a replacement error in `consolidation.error` if another client saved an edit. A successful replacement saves the prepared copy inside the package.

```js
const { jobs: [jobId] } = await client.consolidate(revision, {
  clips: ["voice:a", "voice:b"], start: 0, end: 8, path: "takes/joined.wav",
});
```

In a direct session, use `client.freezeTrack(revision, { track: "keys" })` for a [built-in instrument](guide.md). Follow the same job fields as consolidation. A successful freeze saves pending package edits and the generated WAV together and prepares the new media. To restore the instrument, pass the latest revision to `client.thawTrack(revision, "keys")`. This keeps the media resource and file. Save the package after thawing. In a managed session, the verified desktop initiates the freeze and the draft requires a separate commit.

## Save a portable package

Use `client.packProject` outside transactions to create a new [project package](project-packages.md). Choose an unused absolute path outside the package workspace. Use `copy` for a portable file or `symlink` to link external originals. Authorize access to external media, including retained versions. Try this with the Sketch copy, which needs no external audio.

Review the paths and total bytes before calling `await save()`. The preview writes nothing. Confirmation returns the new project's ID and package path and keeps the original open.

```js
const { revision } = await client.get();
const { resolve } = await import("node:path");
const options = { path: resolve("Road copy.veltopack"), media_mode: "copy" };
const plan = await client.packProject(revision, options);
console.log(plan.project, plan.media_bytes, plan.files);
const save = () => client.packProject(revision, { ...options, preview_id: plan.preview_id });
```

If the source, resource pool or files change, preview again. Large collections can take longer than the default eight seconds. Allow more time with `connect({ timeoutMs: 300000 })`. After a timeout, check the destination before retrying. A completed script job reports the same result in `collection`.

Use `client.collectProject` only to export an archive directory. Supply an unused directory path and follow the same preview and confirmation steps. Its `project.velto` is internal text. Neither the directory nor this file can be opened as a project.

## Discover actions and follow jobs

`listActions()` returns the local catalog, including actions kept private from MCP. Inspect `error` for manifest failures and `describeAction(id)` for `inputSchema`, `when` and permissions. Built-ins and macros return their result directly. For a script, pass `{ arguments, selection, revision }` as the second argument using the revision from the selection query. The default invocation origin is `node`.

Read `status.levels` by project and track ID. The [meter reset](level-meters.md) action needs `transport.write`. Omit `track` to reset Master. For export, inspect `status.exports[].loudness` and `realtime`. Wait for `completed` before using a file. The active device, the original connection and any requested approvals must remain valid for [realtime export](realtime-export.md).

Check `(await client.listCapabilities()).plugin_trust.supported` before displaying trust information. Read the response at runtime if the installed TypeScript declarations omit the field. The verified desktop handles trust and revocation. A script cannot request a native host for [freeze](hosted-freeze.md), configure [separation](separation.md), or retrieve a [relink preview](batch-relink.md) or private MIDI input from another connection.

Invoke an edit script with `preview: true`, then inspect `edits` and `base_revision` in the completed job. For cross-track selections, supply `tracks`, `clip_uids` and a `range` with `start` and `end` in project beats. To follow the job in [events](events.md), match `change_id`. An Action event uses its ID as `origin` and the client label as `source`.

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

## Read and edit keyboard and mouse presets

`client.getKeymaps()` returns the active base preset ID, the preset catalog and the effective base bindings in `preview.keys`. Pass `{ id }` to preview a stored preset or `{ preset }` to validate and preview an inline schema 1 preset. Both forms leave local settings intact. Inspect `preview.added`, `changed`, `removed`, `sources` and `conflicts` by binding ID before applying a change. A `conditional` conflict entry flags bindings with different conditions for review. Use `flatten: true` to get a standalone export in `preset` with inherited bindings included.

Use `key` to look up a complete chord after engine normalization. Use `command` or `binding` to match an exact command or stable binding ID. These filters can be combined and narrow `preview.keys` and `unavailable`. The lookup keeps all matching rows in order, including rows with different `when` conditions. `unavailable` lists IDs that the engine cannot currently resolve or validate, including those referencing unknown commands. These references are preserved as data. Previewing, saving or switching presets grants no action permissions and invokes no commands.

```js
const byKey = await client.getKeymaps({ key: "Ctrl+K Ctrl+T" });
const byCommand = await client.getKeymaps({ command: "velto.tap_tempo" });
const preset = {
  schema: 1, id: "my-shortcuts", version: 1, name: "My shortcuts",
  keys: [{ id: "tap-tempo", key: "Ctrl+K Ctrl+T", command: "velto.tap_tempo", when: "" }],
};
const plan = await client.getKeymaps({ preset });
console.log(byKey.preview.keys, byCommand.preview.keys, plan.preview, plan.unavailable);
```

To save the reviewed definition, call `client.setKeymap(plan.settings_version, { action: "save", preset })` after checking that the settings version is a string. Use the returned version for the next write. A `switch` takes the destination `id`. Use the same `keep_switches` option when previewing and switching. `clone` takes the source `id`, a new `new_id` and a `name`. `rename` takes the preset `id` and its new `name`.

`replace` takes the full ordered `keys` list for the active base map. Start from an unfiltered read and preserve the `id`, `key`, `command` and `when` of unchanged bindings. Pass `{ action: "replace", keys: [] }` to persist an explicitly empty list across restarts. Use `{ action: "reset", binding: id }` to revert one local keyboard override. Omitting `binding` resets keyboard edits by default. Use `{ action: "reset", scope: "both" }` to reset keyboard and mouse edits together.

`active` identifies the keyboard preset and `active_mouse` identifies the mouse preset. Check `mouse_preview.keys`, `mouse_preview.conflicts`, `mouse_preview.sources` and `mouse_unavailable` before applying gestures. In a schema 1 definition, omit `mouse` to inherit gestures or keep the existing ones when there is no base. An empty `mouse: []` explicitly removes gestures. Importing a preset cannot authorize a script.

To keep your keyboard layout, preview the mouse gestures, then apply only the mouse part with `scope: "mouse"`. Use `scope: "keyboard"` to keep your gestures or `scope: "both"` to apply both. To edit gestures, pass the complete ordered list with `{ action: "replace_mouse", mouse }`. Restore one inherited row with `{ action: "reset", scope: "mouse", binding: id }`.

The opaque `settings_version` guards local settings writes independently of project revision and undo. If it is `null`, check `settings_error` from `client.get()` before editing. On `conflict` or a settings error reporting an external edit, refresh the settings and review the change again.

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

After building the engine, run the [connection tests](../tools/velto-js/client.test.mjs) and [headless tests](../tools/velto-js/engine.test.mjs) from the repository root. The connection tests simulate WebSocket replies for workspace selection, guarded undo, proposal versions, snapshot operations, conflicts and denials. The headless tests start an ordinary engine with temporary project copies, settings and unused loopback ports. Only the job test needs Python on `PATH`. With TypeScript available, check the [type examples](../tools/velto-js/types.test.mts) using `tsc --strict --noEmit --module nodenext tools/velto-js/types.test.mts`.

```powershell
node --test tools/velto-js/client.test.mjs tools/velto-js/engine.test.mjs
```

To compare media edits across clients, run the [media tests](../tools/media_tests.py) with Node.js and Python on `PATH`. They use a temporary copy of [Media.veltopack](../examples/Media.veltopack), declared frame bounds and placeholder bytes. The tests compare JavaScript previews with CLI and MCP results and check the permissions of a registered Python Action. They run the [TypeScript client test](../tools/velto-js/media.mts) against the same engine. Add `--gui` to click **Preview** and **Apply** in a headless Inspector and undo the batch from the CLI.

```powershell
cargo build --locked -j 1 -p velto-engine -p velto
python tools/media_tests.py --gui
```
