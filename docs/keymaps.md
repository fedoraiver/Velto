# Keyboard and mouse preset API

English | [中文](keymaps.zh.md)

Choose one preset for the keyboard and mouse together or mix two presets. The engine saves the effective lists in `desktop.keys` and `desktop.mouse_bindings` for dispatch and hints. It keeps both selections, the library and each preset’s local edits in `desktop.keymaps`. Switching preserves [named layers](keyboard.md), extension preferences, project revision and undo history.

## Choose and edit a desktop preset

Open **Settings → Input**. Check which preset is active for each input. Preview Velto or a DAW layout and compare additions, removals and possible conflicts before applying it. Choose both inputs, keyboard only or mouse only. To keep your current shortcuts while trying different piano roll gestures, switch only the mouse. Different `when` conditions can intentionally share a key or gesture.

- [FL Studio, Cubase and Ableton Live](keymaps/k02.md) include contextual switches and split commands.
- [REAPER, Studio One and Pro Tools](keymaps/k03.md) use Windows layouts.
- [Logic Pro and Bitwig Studio](keymaps/k04.md) include a Windows adaptation of Logic Pro for Mac.

To try FL Studio gestures with the default Select tool, apply **FL Studio** to both inputs or just the mouse. Left-click empty space in the piano roll to add a note. Right-click one note to delete just that occurrence, then undo once to restore it. Right-clicking the arrangement does not inherit this erase action. Compare the [FL Studio, Cubase, Live and REAPER mouse mappings](keymaps/k13.md) and [Studio One, Pro Tools, Logic Pro and Bitwig mouse mappings](keymaps/k14.md).

In the Velto mouse preset, `double_left` with `mouseTarget == arrangement_ruler` runs `velto.deselect` when a clip or a current marquee is selected. It keeps the loop range. To reset the range independently, add a separate mouse binding such as `{"key":"shift+left","command":"velto.reset_loop_range","when":"mouseTarget == arrangement_ruler"}`. This desktop action has no factory shortcut. It keeps looping on or off as before. The ruler menu shows the effective bindings for available actions.

To use the FL Studio layout with a personal mixer key, choose **FL Studio**. If the drum layer shares its mixer key, leave **Keep conflicting layer shortcuts** off to use the mixer. Turn it on to keep the layer binding in contention. Apply, enter **My Studio** and choose **Save as**. Keep **Full copy instead of differences** off for a linked preset. In the default layer, find `velto.toggle_mixer`, record a new key and remove any unwanted binding. You can restore a removed binding by ID or reset the edits for a whole input.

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

Import and switching never run commands, install code or grant permissions. Missing commands such as `user.pick` stay in the map. The response lists their binding IDs under `unavailable` for keys or `mouse_unavailable` for gestures. Installing a trusted action still requires [separate approval](automation.md).

## Read, compare and share

Use `get_keymaps` in the CLI or MCP. Omit `id` and `preset` to inspect both active lists, even when their presets differ. Pass `id` to preview a named preset or `preset` to validate a JSON object before saving. Invalid rows report a list index, binding ID and condition where available.

- `presets` lists built-in and local definitions. `active` and `active_mouse` identify the keyboard and mouse selections. Their ordered rows appear in `preview.keys` and `mouse_preview.keys`. Filter either list by `binding`, `command` or `key`. Try `{"command":"note.create_at_pointer"}`, `{"key":"double_left"}` or a full chord. Lookup normalizes modifier order and spelling.
- In each preview, `sources` maps binding IDs to the defining preset, `user` for a personal edit or `retained` for a carried keyboard binding. `added`, `changed` and `removed` compare against the current list by ID.
- Each `conflicts` list reports up to 512 pairs. A longer key sequence can delay a shorter one (`chord_prefix`). Physical and logical keys can coincide (`physical_logical`). A click and double-click on the same target compete for the first click if their button and modifiers match. Different conditions (`conditional`) can be mutually exclusive. When both rows qualify, higher priority wins (`priority`), then the later row (`last_row`). Disabled rows do not compete.
- Copy `preset` to share the current combination or the named preset with its edits. A linked copy of a mixed setup inherits the keyboard preset and stores the complete mouse list. Use `flatten: true` to make both inputs independent of the base. Give a customized built-in a new ID before importing.

## Write local preferences

Supply the returned `settings_version` and one `change` object to `set_keymap`. Each successful write returns `active`, `active_mouse` and the next `settings_version`. On a conflict, read again and reconcile the edits. The engine checks the file again before replacement. A failed write leaves the running configuration unchanged. Whole-desktop writes through `set_settings` also require the token when the existing or incoming desktop contains `keymaps`.

| `change.action` | Other fields | Result |
| --- | --- | --- |
| `save` | `preset` | Create or update a user definition. Keep existing local edits. |
| `clone` | `id`, `new_id`, `name`, optional `inherit` | Save a copy including edits. Use the active keyboard ID to copy a mixed setup. Set `inherit` to false for an independent copy. |
| `rename` | `id`, `name` | Rename a user preset without changing its ID. |
| `switch` | `id`, optional `scope`, `keep_switches` | Select `both` (default), `keyboard` or `mouse`. For keys, omit `keep_switches` to reuse the last choice. Initially the preset takes precedence over conflicting layer keys. Set it to true to keep those keys in contention. |
| `replace` | `keys` | Replace the active base keyboard list. An empty array clears it across restarts and upgrades. |
| `replace_mouse` | `mouse` | Replace the active mouse list. An empty array keeps gestures cleared across restarts and upgrades. |
| `reset` | optional `binding`, `scope` | Revert one binding ID or all personal edits for `keyboard` (default), `mouse` or `both`. |

In an approved Python action, reads need `ui.read` and writes need `keyboard.write`. Submit one change per invocation, separately from previews, project edits and other actions.

```python
def run(ctx):
    state = ctx.keyboard.get_keymaps(id="editing")
    ctx.keyboard.set_keymap(state.settings_version, "switch", id="editing", scope="keyboard")
```

## File format and inheritance

The [shared Rust model](../protocol/src/keyboard/presets.rs) parses schema 1 for built-in, user and imported presets. Start with `{"schema":1,"id":"mine","name":"My map","version":1,"keys":[]}`. Optional `platform` and `reference` describe the source. Each [binding](keyboard.md) has a unique nonempty `id` and keeps `key`, `command`, `when`, `args`, `trigger`, `enabled`, `priority`, `physical` and optional Tap-Hold or presentation fields.

For a derivative, set `base` to an ID and positive version, as in the example. A newer installed base is compatible. Missing or older bases and cycles fail validation. A matching ID in `keys` replaces the entire row in place. New IDs append. Use `removed` for inherited IDs to omit, `enabled: false` to retain an inactive row and `clear: true` to start without any inherited rows, even after upgrades. An empty override list alone inherits the base. Optional `order` records changed precedence by ID.

The optional `mouse` array uses the same row format and its own IDs, `mouse_removed`, `mouse_clear` and `mouse_order`. Use press gestures such as `left`, `double_left`, `right` or `double_right` with optional modifiers and a `when` condition. A target-local command such as `note.create_at_pointer` takes no arguments. Physical keys and Tap-Hold apply only to keyboard rows.

Omit `mouse` to inherit the base gestures. If the entire chain has no mouse definition, switching keeps the current mouse selection. An explicit `"mouse":[]` clears inherited gestures. Velto uses the [factory mouse list](../assets/mouse.json). Velto preserves a saved `desktop.mouse_bindings` list, including an empty list. If the active preset would lose its mouse definition, choose another mouse preset before saving.
