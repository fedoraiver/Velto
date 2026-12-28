# Keyboard preset API

English | [中文](keymaps.zh.md)

A preset supplies the ordered base bindings. The desktop keeps its [named layers](keyboard.md), mouse gestures and extension preferences. The engine saves the active list in `desktop.keys` for dispatch and shortcut hints. It keeps the library and each preset’s local edits in `desktop.keymaps`. These changes leave the project revision and undo history alone.

## Choose and edit a desktop preset

Open **Settings → Keyboard & Layers → Shortcut presets**. The heading names the active preset. Choosing a different entry shows a preview. Search by key, command or source. Check the additions, removals and possible overlaps before choosing **Apply preset**. Different `when` expressions can intentionally share a key. Named performance layers and mouse gestures stay separate.

- [FL Studio, Cubase and Ableton Live](keymaps/k02.md) include contextual switches and split commands.
- [REAPER, Studio One and Pro Tools](keymaps/k03.md) use Windows layouts.
- [Logic Pro and Bitwig Studio](keymaps/k04.md) include a Windows adaptation of Logic Pro for Mac.

To use the FL Studio layout with a personal mixer key, choose **FL Studio**. If the drum layer shares its mixer key, leave **Keep conflicting layer shortcuts** off to use the mixer. Turn it on to keep the layer binding in contention. Apply, enter **My Studio** and choose **Save as**. Keep **Full copy instead of differences** off for a linked preset. In the default layer, find `velto.toggle_mixer`, record a new key and remove any unwanted binding. To recover a removed row, open **Restore bindings** and choose the row. **Reset this preset** discards all local overrides for the current preset.

Choose **New empty preset** to start from scratch. **Copy preset JSON** copies the definition and your changes. A linked copy needs its base. A full copy can travel on its own. Paste it into **Import preset**, choose **Preview import** and apply after review. An ID already in use gets a new ID for the imported copy. Unknown actions stay unavailable until registered and authorized. If another client changes settings before a save, reload the current values and reapply the edit.

## Preview and import

Use the CLI from the [guide](guide.md) to try the [Editing preset](../examples/keymaps/editing.json). Its stable binding IDs change New Project to a chord, remove Save Copy and bind a piano-roll chord to an optional action. Review the first five lines’ output before saving. Choose a new preset ID if you already have a preset with ID `editing`.

```powershell
$preset = Get-Content -Raw .\examples\keymaps\editing.json | ConvertFrom-Json
$query = @{preset = $preset} | ConvertTo-Json -Depth 32
$check = ($query | & $velto get_keymaps - | ConvertFrom-Json).result
$check.preview.conflicts
$check.unavailable
$save = @{settings_version = $check.settings_version
          change = @{action = "save"; preset = $preset}} | ConvertTo-Json -Depth 32
$saved = ($save | & $velto set_keymap - | ConvertFrom-Json).result
@{settings_version = $saved.settings_version
  change = @{action = "switch"; id = "editing"}} | ConvertTo-Json | & $velto set_keymap -
```

Import never runs a command, installs code or grants permissions. Missing commands such as `user.pick` stay in the map. The response lists their binding IDs under `unavailable`. Installing a trusted action still requires [separate approval](automation.md).

## Read, compare and share

Use `get_keymaps` in the CLI or MCP. Omit arguments for the current preset. Pass `id` to preview another one or `preset` to validate a JSON object before saving. Invalid rows report a key index, binding ID and condition where available.

- `presets` lists built-in and local definitions. `active` identifies the selected preset. `preview.keys` contains the resulting ordered rows. Filter these with `binding`, `command` or `key`, including a full chord. Key lookup normalizes modifiers and spelling.
- `preview.sources` maps binding IDs to the defining preset, `user` for a personal edit or `retained` for a carried binding. `added`, `changed` and `removed` compare against the current map by ID.
- `preview.conflicts` reports up to 512 pairs. A longer sequence can delay a shorter one (`chord_prefix`). Physical and logical keys can coincide (`physical_logical`). Different conditions (`conditional`) can be mutually exclusive. When both rows qualify, higher priority wins (`priority`), then the later row (`last_row`). Disabled rows do not compete.
- Copy `preset` to share a definition with its edits. A derived definition normally needs its base. Use `flatten: true` for a self-contained copy. Give a customized built-in a new ID before importing.

## Write local preferences

Supply the returned `settings_version` and one `change` object to `set_keymap`. Use the next version after each successful write. On a conflict, read again and reconcile the edits. The engine checks the file again before replacement. A failed write leaves the running configuration unchanged. Whole-desktop writes through `set_settings` also require the token when the existing or incoming desktop contains `keymaps`.

| `change.action` | Other fields | Result |
| --- | --- | --- |
| `save` | `preset` | Create or update a user definition. Keep existing local edits. |
| `clone` | `id`, `new_id`, `name`, optional `inherit` | Save a new copy including edits. Set `inherit` to false for an independent copy. |
| `rename` | `id`, `name` | Rename a user preset without changing its ID. |
| `switch` | `id`, optional `keep_switches` | Select a preset. Omit the flag to reuse the last choice. Initially the preset takes precedence over conflicting layer keys. Set it to true to keep those keys in contention. A hidden layer key remains available in layouts without that conflict. |
| `replace` | `keys` | Replace the current base list, including personal overrides. An empty array clears it across restarts and upgrades. |
| `reset` | optional `binding` | Revert one binding ID or all personal changes to the active definition. |

In an approved Python action, reads need `ui.read` and writes need `keyboard.write`. Submit one change per invocation, separately from previews, project edits and other actions.

```python
def run(ctx):
    state = ctx.keyboard.get_keymaps(id="editing")
    ctx.keyboard.set_keymap(state.settings_version, "switch", id="editing")
```

## File format and inheritance

The [shared Rust model](../protocol/src/keyboard/presets.rs) parses schema 1 for built-in, user and imported presets. Start with `{"schema":1,"id":"mine","name":"My map","version":1,"keys":[]}`. Optional `platform` and `reference` describe the source. Each [binding](keyboard.md) has a unique nonempty `id` and keeps `key`, `command`, `when`, `args`, `trigger`, `enabled`, `priority`, `physical` and optional Tap-Hold or presentation fields.

For a derivative, set `base` to an ID and positive version, as in the example. A newer installed base is compatible. Missing or older bases and cycles fail validation. A matching ID in `keys` replaces the entire row in place. New IDs append. Use `removed` for inherited IDs to omit, `enabled: false` to retain an inactive row and `clear: true` to start without any inherited rows, even after upgrades. An empty override list alone inherits the base. Optional `order` records changed precedence by ID.
