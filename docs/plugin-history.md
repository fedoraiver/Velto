# Plugin state in project history

English | [中文](plugin-history.zh.md)

Moving a clip, editing an offline plugin and changing track gain share one undo order across clients. The [session](../engine/src/session.rs) retains up to 20 previous valid source texts. A plugin edit replaces a short reference in that text. Restarting preserves the current state on disk and starts a fresh history. This implementation uses simulated adapters only.

## References and recovery

The [project format](guide.md) accepts this top-level declaration after the header and before `finish`.

```text
plugin_state instance plugin version component [controller]
```

- `instance` is a unique stable ID in this project. `plugin` identifies the implementation. Both follow the standard identifier rules. Two instances of one plugin may share bytes while keeping distinct IDs. `version` is the positive 32-bit unsigned state format version. The project revision still orders all edits.
- Each stream uses `sha256:<byte count>:<64 lowercase hex digits>`. Length is canonical decimal, from zero to 64 MiB. The [resource store](../engine/src/plugin_state/resources.rs) resolves the digest to `.velto-resources/<digest>.blob` beside the document. The controller stream may be absent or empty. The engine preserves unknown bytes in both streams.
- Opening a file parses references without reading blobs or loading plugins. A missing resource leaves a placeholder. Unrelated text edits still work. Restore the original bytes at the expected digest before retrying an affected edit or history step. A length or digest mismatch fails the read. The engine refuses symbolic links and Windows reparse points at the store and blob paths.
- Keep the resources with the project when moving or backing it up. `save_copy`, `save_template`, `new_from_template`, automatic backups and `recover_backup` carry the [project pool](guide.md), including unused versions and protection. Cross-directory copies transfer up to 256 MiB of distinct blobs. A failed copy leaves the destination document unpublished. [Recovery](../engine/src/session/backups.rs) calls [copy_resources](../engine/src/resource_pool.rs) with the source text, original path, destination path and destination text. Each template and `.velto-backup` filename has a separate manifest even when project IDs match.
- Files are immutable and shared within a directory. Undo, redo, dropping old history and branching leave resources intact. The engine syncs immutable blobs and atomically replaces the pool manifest before replacing the project text. A failed project rename may leave unused resources. The original text still selects the live versions and history stays in place. The engine never sweeps the directory because another document, backup or template may still reference a file.

## Trusted adapter interface

The [control-thread interface](../engine/src/session/plugin_history.rs) takes the current revision and a `Target` containing the instance ID, plugin ID and expected version. A mismatch fails before calling the adapter.

1. `insert_plugin_state` records an initial `Snapshot`. `plugin_snapshot` reads and verifies the referenced streams on demand. `attach_plugin` restores an explicitly supplied adapter without adding history. Switching projects or accepting a valid external reload clears bindings. Restoring a deleted declaration also leaves it unbound.
2. `edit_plugin_state` checks the current capture against the stored bytes and passes a private copy to one edit closure. A closure can change several fields and both streams together. An error discards the copy. Identical bytes preserve the revision, history and redo availability.
3. `Adapter::stage` restores into a detached instance with notifications suppressed. `capture` must return the proposed bytes exactly. The engine checks the resources and rechecks the original project before replacing it. Only then does it install the staged instance and advance history. Failure preserves the previous instance and history position.
4. Any client can send `undo` or `redo` with the latest revision. Changed states follow the same verification and staging rules. Restoration moves the existing history entry once. A real edit after undo clears redo.

The engine reports `conflict` for a stale revision, an external project write or a diverging live capture. An unbound instance with intact resources rejects edits with `denied`. Missing or corrupt resources return `io`. Invalid identifiers, incompatible versions and failed adapter readback return `invalid`.

Source text, templates and recovery data grant no trust. Clients can inspect references with `source`. On a valid project, `apply` and `replace` cannot introduce or retarget state. Explicit deletion removes the declaration and leaves the bytes alone. No client command or script transaction supplies a resource path, reads raw state or binds an adapter. Real plugin loading, editor callbacks and audio processing remain outside this interface.

The [offline parameter example](adapters.md) uses an explicit local startup binding and the same two streams. A successful single-instance parameter transaction stages all edits on one private snapshot, verifies readback and publishes one project change. A preview validates the proposal without saving or replacing the active instance.

## Silent acceptance test

The [session tests](../engine/src/session/plugin_history/tests.rs) move a MIDI clip, draw a simulated LFO curve, edit a simulated EQ value, change track gain, reorder modules and their controller selection in one transaction, then switch presets. Two client connections alternate undo from step 6 to 1 and redo from 1 to 6. Each step checks identities, positions, gain, both instances, the file, revision and history availability.
