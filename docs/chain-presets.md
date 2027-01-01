# Reuse a plug-in chain in another project

English | [中文](chain-presets.zh.md)

A chain preset copies the inserts on one linear track. You can append it to another track in any project using the same local library. Applying it leaves the new plug-ins offline. It never scans a module, opens an editor or grants permission to load code.

## Save a chain

1. Select a track with at least one plug-in. A mixer network's source and generated tracks cannot save or receive a chain.
2. If you need changes made in a native editor, use **Save plug-in state** first. The library reads only [state committed to the project](plugin-history.md).
3. In **Inspector**, open **Chain presets**. Enter a name of 1 to 64 printable characters and choose **Save entire chain**. Saving leaves the project revision and undo history unchanged.

The preset preserves insert order, empty slots, latency in frames, processor identities and bypass settings. It also saves compatible component and controller state, per-instance key maps, instrument parts and plug-in parameter curves. Links between included curves stay editable. An axis driven from outside the chain becomes a local shape. ARA documents belong to their clips and cannot replace plug-in state.

## Preview and apply

1. Select the destination and open **Chain presets**. Choose a preset by name and ID, then select **Preview chain mappings**. Existing inserts stay in place. The combined limit is 16 slots. A preset containing shared instrument parts requires an empty chain.
2. Map each external track to a track, and each external insert to an insert. For example, map `drums:trigger` to `kick:gate`. The bus number stays the same. Route all mapped inserts from one source track to the same destination track. **Skip this route** omits an optional send or keeps the destination's current main output. You must choose a destination for each instrument part.
3. Inspect the processor identities. For a missing, changed or unverified module, explicitly choose **Keep unverified or missing plug-ins offline** to retain its original identity as a placeholder. A different build cannot substitute for it. Stop affected plug-ins before changing their routing.
4. Choose **Check mappings** after changing a choice. Review the final main output and sends under **Destination routing**. Select **Apply plug-in chain** to commit one undo step, or **Cancel** to leave the project untouched.

Undo removes the appended chain and its routing together. Redo restores the same IDs. A new import after undo allocates fresh IDs, including for curve sources retained in the resource pool. The library entry survives undo.

## Commands and permissions

| Operation | Input and result |
| --- | --- |
| `list_chain_presets` | No arguments. Read `presets` and the number of unreadable manifests in `skipped`. |
| `save_chain_preset` | Send `revision`, `track` and `name`. Keep the returned `preset.id`. |
| `preview_chain_preset` | Send the destination `revision`, `track` and `preset` ID. Read `references` to see required endpoints marked `true`. Repeat with `mappings` and, if needed, `allow_missing: true`. Use `@skip` only for optional endpoints. Inspect `problem`, `resolved` and `selection`. |
| `apply_chain_preset` | Send the fields of the reviewed `selection` plus its `confirmation`. The engine rechecks the library, processor evidence, revision and proposed text. The reply maps old IDs to new IDs in `instances` and `slot_ids`. |

In a managed session only the verified desktop with global `plugins` and `files` access can use the library. Applying also needs `edit` and `structure`. A participant cannot borrow these rights through a built-in action or a transaction.

A [script](automation.md) invokes one `velto.` action at a time, separately from edits and script previews. All four require `actions.invoke`, `project.read`, `plugins.read` and `files.read`. To save or apply a preset, add `plugins.write` and `files.write`. To apply it, add `project.write` as well. Read `chain_presets` on the completed job.

## Library and recovery

The engine appends `.chains` to the settings filename in the same directory. For example, `settings.json` uses `settings.json.chains`. The library accepts up to 1,024 entries, 8 MiB per manifest and 256 MiB of distinct state per preset. Commands accept library IDs only.

If the selection, project revision or catalog changes, preview again. For missing or corrupt state, restore a verified copy or save a new preset from the source project. A failed project commit can leave unreferenced immutable state blocks in the destination. It leaves project text and undo history unchanged.
