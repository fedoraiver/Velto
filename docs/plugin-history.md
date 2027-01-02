# Plugin state in project history

English | [中文](plugin-history.zh.md)

Clip moves, plug-in edits and track gain changes share one undo order within a workspace. A plug-in edit replaces a short reference in the project text. The [session](../engine/src/session.rs) can restore retained history when you reopen the workspace. The [history limits](studio.md) default to 20 steps while open and 20 after closing. You can adjust them separately.

## Devices in the Inspector

Select a track. In **Inspector**, open **Plug-in devices** and choose **Add plug-in**. You can choose a processor from the discovery results under **Plug-ins** in **Settings** or place an existing state with a known class. For an offline placeholder, select a format and enter its processor ID. Opening the list never starts discovery, scans a module, loads code or opens an editor. Only a running host sets `load_authorized` for its instances.

Use the [launcher](guide.md) or `velto-engine --desktop` so the engine starts and authenticates the desktop. From that desktop you can [find plug-ins or run a native scan](plugin-discovery.md), [start or restart a live host](plugin-host.md) and open a native editor without a Velto confirmation dialog. Windows and plug-in vendors may still prompt you. Native scans and live hosts run plug-in code with your Windows account privileges. Offline exports with plug-ins still require separate approval.

The following top-level line places instance `fx` in insert `input` on track `keys`. Declare `insert input 0` inside that track. The last two fields are the module SHA-256 fingerprint (or `-` for unpinned) and `on` or `bypass`. A separate optional `plugin_state` with the same instance ID references the state streams. A new device without a snapshot has no state version yet.

```text
plugin_device fx keys input vst3 0123456789ABCDEF0123456789ABCDEF - on
```

Call `list_plugin_devices` to get `project_id`, `revision`, ordered `devices`, `unplaced` states and `presets`. The instance ID stays stable within a project. The format and class identify the processor type. A fingerprint pins one module build. A matching build still reports `unauthorized`. Other possibilities are `unknown`, `missing`, `unpinned` and `fingerprint_mismatch`. An explicit offline adapter binding only affects `bound`. Each retained snapshot has a content version distinct from the state format version and project revision.

```json
{"op":"edit_plugin_device","revision":42,"action":"add","track":"keys","new_instance":"fx","class_id":"0123456789ABCDEF0123456789ABCDEF"}
```

- `add` takes a track, class ID and optional fingerprint. `place` also takes the existing unplaced `instance`. Use the class and fingerprint of any bound adapter. For `add`, `place` and `replace`, `format` defaults to `vst3`. Pass `"format":"clap"` and the exact `cid` as `class_id` for CLAP. The project writes, for example, `plugin_device fx keys input clap "org.example.Echo" - on`. The state key is `clap_` followed by the lowercase SHA-256 digest of the exact UTF-8 ID. Version 1 uses the component stream alone. New VST3 streams use `vst3_<uppercase class ID>` as the plugin ID.
- For VST2, pass `"format":"vst2"` and the scanned `cid` as `class_id`. Velto accepts eight hexadecimal digits other than `00000000` and normalizes lowercase to uppercase. For example, `plugin_device fx keys input vst2 ABCD0001 - on` is unpinned. Supply the matching DLL fingerprint separately for hosting. Its `plugin_id` is `vst2_ABCD0001`. Even an unplaced `vst2_` state requires a valid ID, version 1 and a single component with no controller. A VST3 adapter cannot bind this state. If the device declares `-`, pin the matching fingerprint in the device declaration first, for example with `edit_plugin_device` and `action: "replace"`. `control_plugin_host` takes no fingerprint argument.
- On macOS arm64, [Audio Units](audio-units.md) use `auv2` or `auv3` and a 24-digit hexadecimal `class_id`. A saved `plugin_id` such as `auv3_61756D756162436476656E64` includes the generation. Only version 1 component state is valid, even before placement. Windows preserves these references through unrelated edits and saves. It cannot create, place or copy an Audio Unit.
- `move` takes a destination track or zero-based position among all inserts. Omitting the position appends the device. Incoming sidechains follow it, including when a slot ID collides. A routing cycle fails the whole edit. Disconnect incoming sidechains before `delete`. Disconnect auxiliary output sends before deleting a device or moving it to another track. A reorder on the original track preserves the taps.
- `copy` shares the immutable bytes, including unknown formats. `replace` keeps the insert and routes and starts a new instance with the supplied class. For `add`, `copy` or `replace`, supply a fresh `new_instance` or read the generated `instance_id` from the result. A copy or replacement never inherits a binding.
- `add`, `place`, `copy` and `replace` can write a `// velto-plugin` comment immediately above a pinned device. Velto needs an unambiguous catalog match by format, class and fingerprint. The comment stores the instance and identity alongside the name, vendor and role. It is a display hint only. For an older pinned device send `{"op":"edit_plugin_device","revision":42,"action":"annotate","instance":"fx"}` with current values. A missing match returns `invalid`. A repeated identical annotation leaves history unchanged. Viewing a project never generates comments.
- `bypass` takes a Boolean `bypassed`. **State presets** lists snapshot hashes. Protect one to retain it independently of current users. Use action `preset` with a `preset` resource ID to recall the saved streams. For a device with state, the plugin ID and state format version must match. For an initial snapshot on `add` or `replace`, the plugin ID must match the class.
- Use the latest `revision` for each write. Each change joins the shared undo order. A single `edit_plugin_device` can also be previewed or committed in a transaction. Scripts read `ctx.project.plugin_devices` with `project.read` and `plugins.read`. Use `tx.edit_plugin_device(action, **fields)` with `project.write` and `plugins.write`. Keep parameter writes in a separate transaction.

## Native editor requests

Start a [VST2, VST3 or CLAP worker](plugin-host.md) and check `editor_supported` before requesting a view. VST2 and CLAP windows keep their own shortcuts and use explicit state capture. Without a running instance, the [editor command](../engine/src/session/plugin_editor.rs) returns `denied`. For simulated edits, use **Parameters** on an explicitly bound [offline adapter](adapters.md). Successful offline undo provides no evidence of native plugin restoration.

With a host connected, refresh **Plug-in devices**. For each running instance with `editor_supported: true` in `list_plugin_hosts`, the `editors` map in `list_plugin_devices` reports `generation`, `editor_open`, `editor_focused`, `text_input`, `pending` and `error`. The GUI or CLI can send `control_plugin_editor` with the current `revision`, `instance`, `generation` and an `action`. On Windows x64, the CLI and a separately launched GUI need local approval for each host start, restart or editor opening unless a saved trust record matches. Client labels and ordinary preferences cannot grant this access. MCP and scripts cannot start a host or control its windows.

- `open` targets one running instance. Before opening the view, the engine rechecks the project, module, class, fingerprint, instance and host generation. A revision change invalidates a pending approval. Once the worker begins opening the editor, unrelated edits can proceed. The same instance and host generation must still be active. Cancelling during opening closes the view when it arrives. Even without a dialog, `pending: true` means the request is still in progress. Refresh to check `editor_open` and `error`.
- `focus` targets an open view. `close` cancels a pending request or closes the view. When VST3 automatic saving is enabled, closing from Velto first checks for a change. The host owns the window, per-monitor scaling, size negotiation and teardown. No native handle crosses the API.
- Open a VST3 editor directly from the authenticated desktop to use its **Undo** and **Redo** bindings without another prompt. If the CLI or a separate GUI requests the window while that desktop is connected, Velto asks separately whether to enable those shortcuts until the window closes. Declining leaves the view usable. Focus the Velto frame itself to use the shortcuts. Plug-in controls, text fields, menus and popups keep their input. A separate GUI, CLI or script cannot supply a map or report a key.

In **Settings**, open **Keyboard & Mouse** to change `velto.undo` and `velto.redo`. The desktop resolves the current `key`, `command` and `when` for `panel == plugin_editor` and window `plugin.<instance>.<generation>`. Removing all bindings disables the shortcuts. Only available press bindings participate. The frame supports up to 64 sequences of one to eight steps with letters, digits, navigation keys and function keys. Unsupported sequences, hold and release actions stay inactive. Escape, a missed continuation, two seconds between steps, a focus change or a new map cancels a chord.

The [private channel](../engine/src/session/plugin_editor/bindings.rs) carries effective bindings to the host. The window matches them locally and returns only a completed match identifier. The engine rechecks the map and revision before running the same project `undo` or `redo` once. Closing the desktop, losing the host or switching projects ends access. Public snapshots never include input. The checks use simulated events and a silent worker. Native plug-in behavior remains unverified.

## Save native edits

Check the instance in `list_plugin_hosts`. For VST3 with `state_history: "notified_gestures"`, a completed `beginEdit` / `performEdit` / `endEdit` sequence for one parameter can add one undo step. Intermediate values, an unchanged snapshot, playback and restoration add none. Check the new revision and the instance's preset in `list_plugin_devices` before stopping. The host cannot automatically distinguish individual edits that a plug-in does not report.

For VST2 or CLAP with `state_history: "explicit_capture"`, save each change you want to undo separately. Do the same for VST3 edits that the plug-in does not report. Finish editing, open **Plug-in devices** in **Inspector** and choose **Save plug-in state** before the next edit. A running instance must report `can_save_state: true`. A local GUI or CLI can also send `control_plugin_host` with `action: "save_state"`, the current `revision`, `instance` and `generation`. This does not open a window or authorize a new host. The worker reads the live state twice and compares the bytes. For VST3 it also verifies the snapshot on a separate instance. A pending gesture must finish first. If a read fails or the two reads disagree and the group remains healthy, finish editing and retry **Save plug-in state**. The saved reference and history stay in place.

A first saved reference or a change since the last saved snapshot adds one undo step, even if several edits occurred between saves. Saving the same reference again leaves redo intact. Velto still checks the saved component and any controller data. Missing or corrupt data returns `io`. Restore the affected resources before retrying. To undo two unreported changes separately, save after each one.

VST2 stores up to 64 MiB in one component. `V2C1` holds the bank chunk for a plug-in that declares chunk support. Otherwise `V2P1` records the current program selection, if any, and normalized parameter values. This second form cannot preserve private data outside those values. A failed bank read does not fall back to a parameter snapshot. Check the saved reference and revision before stopping the host.

### Automatically check an open VST3 editor

Under **Plug-in devices** in **Inspector**, open the editor and choose **Auto-save on focus loss or close…**. Enabling it requires separate local confirmation for this window, even on the authenticated desktop. The option starts off and ends when the view closes or the host stops. **Turn off auto-save** leaves the editor open. Manual saving stays available.

A local GUI or CLI can request the same confirmation for an instance with `can_auto_save: true`. Use `disable_auto_save` to cancel the request or turn it off. Check `list_plugin_devices.editors[instance]` for `auto_save_pending`, `auto_save` and `error`. A pending request grants nothing. MCP and scripts cannot enable it.

```json
{"op":"control_plugin_editor","revision":42,"instance":"fx","generation":7,"action":"enable_auto_save"}
```

The engine uses the window status it already receives. It checks the two streams once on observed focus loss and before **Close editor** or `close`. It does not poll for state changes. Changes since the last verified snapshot form one undo step. Matching the saved state or the unsaved startup state leaves the revision and redo stack intact. Check the returned revision after closing.

Brief focus changes can go unobserved. Closing the native window directly or stopping the host can skip the last check. If the view has closed, use **Save plug-in state** while the host is still running. Check `auto_save_error` on the instance in `list_plugin_hosts` or the device's editor entry. A pending gesture blocks the check and leaves an explicit close unfinished. Finish editing and try again. If verification or the working copy write fails while the group remains healthy, the editor stays open after a close request. Correct the problem and try again. A failed check adds no history step.

### Verification and restoration

For VST3 the worker checks the component and any controller stream on a detached instance. For a notified gesture it also verifies the final normalized value. Serialization runs on the worker control thread. The engine checks the approved generation, placement, instance, state format, previous references and stream digests before saving through the same [resource pool](guide.md) as `edit_plugin_parameter`. Native state capture grants no new parameter access. Overlapping gestures, a processor that has yet to reflect the final value, or a failed readback can prevent a safe commit.

The worker keeps the old reference until the engine replaces the working copy. If the write fails, the live sound can still differ from the saved state. If the worker fails after the write and cannot confirm it, the new reference remains the recovery point. Check `failed[].error` in `list_plugin_hosts` for the affected generation. Save the project to include the change in the `.veltopack` file.

For a running instance, undo and redo verify the live state before restoring the requested bytes with notifications suppressed. Undo of a first capture can restore the initial state retained in the session, even after a [restart](plugin-host.md). A failed live restore retires the affected group and keeps the saved project and history position. Check `failed[].error` for the matching generation in `list_plugin_hosts` and any top-level `error`. You can retry the history step offline.

For a failed group, check `failed[].restartable` in `list_plugin_hosts`. Even when you restart directly from the authenticated desktop, the engine verifies the failed generation, the original devices and the checkpoint. The [silent worker tests](../engine/src/session/plugin_host/state_tests.rs) use a private fixture without the native loader or processing thread. Real plug-ins remain untested.

## References and recovery

The [project format](guide.md) accepts this top-level declaration after the header and before `finish`.

```text
plugin_state instance plugin version component [controller]
```

- `instance` is a unique stable ID in this project. `plugin` identifies the implementation. Both follow the standard identifier rules. Two instances of one plugin may share bytes while keeping distinct IDs. `version` is the positive 32-bit unsigned state format version. The project revision still orders all edits.
- Each stream uses `sha256:<byte count>:<64 lowercase hex digits>`. Length is canonical decimal, from zero to 64 MiB. The [resource store](../engine/src/plugin_state/resources.rs) resolves the digest to `.velto-resources/<digest>.blob` beside the internal `project.velto` in the package workspace. For VST3 the controller stream may be absent or empty. VST2 and CLAP omit it. The engine preserves unknown bytes in the stored streams.
- Opening a `.veltopack` [verifies its contents](../engine/src/package.rs), including referenced blobs, without loading plugins. A missing or corrupt required blob prevents opening the package. Parsing the internal text alone reads only references. If a resource goes missing in an open session, its placeholder still permits unrelated text edits. Restore the original bytes at the expected digest before retrying an affected edit or history step. A length or digest mismatch fails the read. The engine refuses symbolic links and Windows reparse points at the store and blob paths.
- To make a copy you can open, preview and confirm [`pack_project`](../engine/src/session/pack.rs) with a new `.veltopack` path. The package carries the [project pool](guide.md), including unused versions and protection flags. `collect_project` exports an archive directory. Neither the directory nor its internal `project.velto` can be opened as a project.
- `save_template` and automatic backups preserve the pool. Each template and `.velto-backup` filename has a separate manifest even when project IDs match. `new_from_template` and [`recover_backup`](../engine/src/session/backups.rs) each create a new `.veltopack` without overwriting an existing file. [Cross-directory resource copies](../engine/src/resource_pool.rs) transfer up to 256 MiB of distinct blobs. A failed copy leaves the destination unpublished.
- Internal documents in the same directory share immutable blobs. Undo, redo, dropping old history and branching leave resources intact. The engine syncs immutable blobs and atomically replaces the pool manifest before replacing the project text. A failed project rename may leave unused resources. The original text still selects the live versions and history stays in place. The engine never sweeps the directory because another document, backup or template may still reference a file.

## Trusted adapter interface

The [control-thread interface](../engine/src/session/plugin_history.rs) takes the current revision and a `Target` containing the instance ID, plugin ID and expected version. A mismatch fails before calling the adapter.

1. `insert_plugin_state` records an initial `Snapshot`. `plugin_snapshot` reads and verifies the referenced streams on demand. `attach_plugin` restores an explicitly supplied adapter without adding history. A new session does not inherit bindings. Accepting a valid external reload clears them. Restoring a deleted declaration also leaves it unbound.
2. `edit_plugin_state` checks the current capture against the stored bytes and passes a private copy to one edit closure. A closure can change several fields and both streams together. An error discards the copy. Identical bytes preserve the revision, history and redo availability.
3. `Adapter::stage` restores into a detached instance with notifications suppressed. `capture` must return the proposed bytes exactly. The engine checks the resources and rechecks the original project before replacing it. Only then does it install the staged instance and advance history. Failure preserves the previous instance and history position.
4. Send `undo` or `redo` with the current workspace revision and the required permissions. For `transaction_id`, use `status.undo_id` or `status.redo_id` respectively. Managed clients must supply this ID unless they are the verified desktop. Direct sessions may omit it. Changed states follow the same verification and staging rules. Restoration moves the existing history entry once. A real edit after undo clears redo.

The engine reports `conflict` for a stale revision, an external project write or a diverging live capture. An unbound instance with intact resources rejects edits with `denied`. Missing or corrupt resources return `io`. Invalid identifiers, incompatible versions and failed adapter readback return `invalid`.

Source text, templates and recovery data grant no trust. Clients can inspect references with `source`. On a valid project, `apply` and `replace` cannot introduce or retarget state. Explicit deletion removes the declaration and leaves the bytes alone. No client command or script transaction supplies a resource path, reads raw state or binds an adapter. Real plugin loading, editor callbacks and audio processing remain outside this interface.

The [offline parameter example](adapters.md) uses an explicit local startup binding and the same two streams. A successful single-instance parameter transaction stages all edits on one private snapshot, verifies readback and publishes one project change. A preview validates the proposal without saving or replacing the active instance.

## Silent acceptance test

The [session tests](../engine/src/session/plugin_history/tests.rs) move a MIDI clip, draw a simulated LFO curve, edit a simulated EQ value and change track gain. The fifth edit reorders modules and their controller selection in one transaction. The sixth switches presets. Two client connections take turns undoing steps 6 through 1 and redoing steps 1 through 6. At each step, the tests check identities, positions, gain, both instances, the file, revision and history availability.
