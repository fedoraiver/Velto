# Keyboard and mouse preset API

English | [中文](keymaps.zh.md)

Choose one preset for both inputs or a separate preset for each. The engine saves the effective bindings in `desktop.keys` and `desktop.mouse_bindings`. The desktop uses those bindings to dispatch commands and display hints. The engine stores both selections, the library and each preset's local edits in `desktop.keymaps`. Switching preserves [named layers](keyboard.md), extension preferences, project revision and undo history.

Velto's default layout and all eight built-in presets bind `escape` to `velto.close_last_floating_window`. Only this action accepts Esc without modifiers. Even if you change or remove the binding, Esc can still cancel a sequence or reset a performance layer and release its notes.

## Choose and edit a desktop preset

Open **Settings → Keyboard & Mouse**. Check which preset is active for each input. Preview Velto or a DAW layout and compare additions, removals and possible conflicts before applying it. Choose both inputs, keyboard only or mouse only. To keep your current shortcuts while trying different piano roll gestures, switch only the mouse. Different `when` conditions can intentionally share a key or gesture.

- [FL Studio, Cubase and Ableton Live](keymaps/k02.md) include contextual switches and split commands.
- [REAPER, Studio One and Pro Tools](keymaps/k03.md) use Windows layouts.
- [Logic Pro and Bitwig Studio](keymaps/k04.md) include a Windows adaptation of Logic Pro for Mac.

To try FL Studio gestures with the default Select tool, apply **FL Studio** to both inputs or just the mouse. Left-click empty space in the piano roll to add a note. Right-click one note to delete just that occurrence, then undo once to restore it. Right-clicking the arrangement does not inherit this erase action. Compare the [FL Studio, Cubase, Live and REAPER mouse mappings](keymaps/k13.md) and [Studio One, Pro Tools, Logic Pro and Bitwig mouse mappings](keymaps/k14.md).

In every factory mouse preset, double-clicking the loop band below the Arrangement ruler resets the loop range to the entire song. The `arrangement-ruler` binding runs `velto.reset_loop_range` on `double_left` when `mouseTarget == arrangement_loop_band`. It preserves the selection and the loop switch. To clear a selected clip or a current marquee while keeping the loop range, choose **Deselect clip** in the ruler menu. You can bind `velto.deselect` separately. The menu shows the effective bindings.

The ruler rows use `mouseTarget == arrangement_ruler`. To change the reset gesture without affecting ordinary ruler clicks, keep the loop band as the target. For older lists without a preset snapshot, Velto moves only a row that exactly matches the old factory binding and has no recorded override. Rebound, removed or explicitly cleared bindings stay as saved.

To use the FL Studio layout with a personal mixer key, choose **FL Studio**. If the mixer and the Drums layer share a key, leave **Keep conflicting layer shortcuts** off to use the mixer. Turn it on to let the layer binding compete for the key. Apply, enter **My Studio** and choose **Save as**. Keep **Full copy instead of differences** off for a linked preset. In the default layer, find `velto.toggle_mixer`, record a new key and remove any unwanted binding.

Unmodified preset rows can follow factory updates. Personal bindings, removals and explicitly empty lists survive restarts and upgrades. To recover a shortcut or click, select the active preset and expand **Restore keyboard bindings** or **Restore mouse bindings**. Hover over a row to check its ID and restore just that row. **Reset this preset** discards all personal edits for that input and returns to the selected preset's definition.

Choose **New empty preset** to start from scratch. **Copy preset JSON** copies the definition and your changes. A linked copy requires its base preset. You can import a full copy on its own. Paste it into **Import preset**, choose **Preview import** and apply after review. If the ID is already in use, Velto assigns the imported copy a new one. Unknown actions stay unavailable until registered and authorized. If another client changes settings before a save, reload the current values and reapply the edit.

## Saving a project

The [Velto keyboard](../assets/keyboard.json) and all eight DAW presets use these shortcuts in a focused window outside text fields and terminals. If you have a draft in **Source → Raw source**, apply it to the working copy or discard it before saving the package. A key binding grants no permissions.

- **Ctrl+S** (`velto.save`) calls `save_package` to write directly to the open `.veltopack`. In a shared workspace this saves **everyone's pending edits**. Managed sessions require `edit` and `save`. The first successful save also records the current project ID if the package lacks one.
- **Ctrl+Shift+S** (`velto.save_as`) opens **Save As…**. In FL Studio this shortcut works only outside Mixer. Choose a new destination, preview it and select **Save and open**. Velto creates an independent package with a new project ID and empty undo history, then opens and focuses its window. The original stays open with its pending edits. If opening or focusing fails after creation, check **Settings → Sessions** for the new project before trying again.
- **File → Save a copy…** (`velto.copy`) creates an independent package with empty history and leaves you in the original. It has no factory shortcut. **Save as template** (`velto.save_template`) remains a separate action.

Check the binding's `command` to see what a key does. A custom Ctrl+Shift+S bound to `velto.copy` still saves a copy. The factory **Save As** command is `velto.save_as`. The binding IDs are `velto.copy` for Velto, `fl_studio.copy` for FL Studio, `cubase.copy` for Cubase and `live.copy` for Live. The other five use their preset ID followed by `.save_as`. To restore just **Save As** in the active Velto preset, use `{"action":"reset","scope":"keyboard","binding":"velto.copy"}` as the `change` in `set_keymap`.

## Zoom and pan

In **Settings → Keyboard & Mouse → Keyboard & Layers**, edit zoom keys for the active preset. In Velto, **Ctrl+Plus** or **Ctrl+Equals** zooms in, with or without Shift. **Ctrl+Minus** zooms out, **Ctrl+0** resets zoom and **F** fits the content. Each alternative has its own binding. DAW presets keep their own keys and conditions. For example, Ctrl+= toggles Mixer in Pro Tools.

Keyboard zoom targets the focused view. In Arrangement, Piano roll, Steps and the standalone Curves panel, `velto.zoom_in` and `velto.zoom_out` change both axes. For horizontal zoom, bind `velto.zoom_in_x` and `velto.zoom_out_x`. For vertical zoom, use `velto.zoom_in_y` and `velto.zoom_out_y`. Embedded curves follow their host editor. Mixer and the routing canvas zoom uniformly. **Fit** (`velto.fit`) frames the current canvas and still lets you zoom out farther. **Reset zoom** (`velto.zoom_reset`) restores the default scale.

In **Raw source**, zoom changes only the editor font. Fit and Reset zoom both restore its default size. The editor keeps ordinary wheel scrolling.

Wheel, drag and pinch gestures use the panel and control under the pointer. All presets share `desktop.zoom_bindings`, separate from keyboard and mouse click lists. The factory rows below use a dash for an empty `when`.

| Gesture | `when` | Command | Effect on a canvas with independent axes |
| --- | --- | --- | --- |
| `wheel` | `mouseTarget == content` | `view.scroll` | Scroll in the wheel direction |
| `shift+wheel` | — | `view.scroll_x` | Scroll horizontally |
| `drag_middle` | `mouseTarget == content` | `view.pan` | Drag to pan |
| `ctrl+wheel` | — | `view.zoom_x` | Zoom horizontally |
| `ctrl+shift+wheel` | — | `view.zoom_y` | Zoom vertically |
| `ctrl+alt+wheel` | — | `view.zoom_both` | Zoom both axes |
| `wheel` | `mouseTarget != content` | `view.zoom_control` | Zoom the axis of the hovered scrollbar |
| `pinch` | — | `view.zoom_both` | Zoom both axes |

Open **Settings → Keyboard & Mouse → Mouse → Zoom and pan gestures**. Use **Effective gestures** to check a panel. To zoom the pitch axis in the piano roll with Ctrl+wheel, add a higher-priority row for `view.zoom_y`. Set `when` to `panel == piano && mouseTarget == content`. Later rows win ties. **Clear gestures** saves an empty list. Switching presets leaves it empty. **Reset gestures** restores only this shared list.

## Preview and import

Use the CLI from the [guide](guide.md) to try the [Editing preset](../examples/keymaps/editing.json). It changes New Project to Ctrl+K then Ctrl+N and assigns Ctrl+K then Ctrl+P to the optional piano-roll action `user.pick`. Its `removed` list names the binding ID `velto.copy`, so the preset omits Ctrl+Shift+S for **Save As** and inherits Ctrl+S for **Save**. Run the first five lines and check for conflicts and unavailable commands before saving. If you already use the ID `editing`, choose a new ID.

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

Velto never runs commands, installs code or grants permissions when you import or switch presets. Missing commands such as `user.pick` stay in the map. The response lists their binding IDs under `unavailable` for keys or `mouse_unavailable` for gestures. Installing a trusted action still requires [separate approval](automation.md).

## Read, compare and share

Use `get_keymaps` in the CLI or MCP. Omit `id` and `preset` to inspect both active lists, even when their presets differ. Pass `id` to preview a named preset or `preset` to validate a JSON object before saving. Invalid rows report a list index, binding ID and condition where available.

- `presets` lists built-in and local definitions. `active` and `active_mouse` identify the keyboard and mouse selections. Their ordered rows appear in `preview.keys` and `mouse_preview.keys`. Filter either list by `binding`, `command` or `key`. Try `{"command":"note.create_at_pointer"}`, `{"key":"double_left"}` or a full chord. Lookup normalizes modifier order and spelling.
- In each preview, `sources` maps binding IDs to the defining preset, `user` for a personal edit or `retained` for a carried keyboard binding. `added`, `changed` and `removed` compare against the current list by ID.
- Each `conflicts` list reports up to 512 pairs. A longer key sequence can delay a shorter one (`chord_prefix`). Physical and logical keys can coincide (`physical_logical`). A click and double-click on the same target compete for the first click if their button and modifiers match. Keyboard previews skip pairs whose conditions cannot both hold, including bindings that require different focused editors. The preview keeps pairs whose conditions overlap or may overlap. `conditional` marks different conditions on the same key. When both rows qualify, higher priority wins (`priority`), then the later row (`last_row`). Disabled rows do not compete.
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
| `replace_mouse` | `mouse` | Replace the active click bindings. An empty array keeps them cleared across restarts and upgrades. The shared navigation gestures stay unchanged. |
| `reset` | optional `binding`, `scope` | Revert one binding ID or all personal edits for `keyboard` (default), `mouse` or `both`. |

In an approved Python action, reads need `ui.read` and writes need `keyboard.write`. Submit one change per invocation, separately from previews, project edits and other actions.

```python
def run(ctx):
    state = ctx.keyboard.get_keymaps(id="editing")
    ctx.keyboard.set_keymap(state.settings_version, "switch", id="editing", scope="keyboard")
```

## File format and inheritance

The [shared Rust model](../protocol/src/keyboard/presets.rs) parses schema 1 for built-in, user and imported presets. Start with `{"schema":1,"id":"mine","name":"My map","version":1,"keys":[]}`. Optional `platform` and `reference` describe the source. Each [binding](keyboard.md) has a unique nonempty `id` and keeps `key`, `command`, `when`, `args`, `trigger`, `enabled`, `priority`, `physical` and optional Tap-Hold or presentation fields.

To inherit from another preset, set `base` to its ID and a positive version number, as in the example. A newer installed base is compatible. Missing or older bases and cycles fail validation. A matching ID in `keys` replaces the entire row in place. Velto adds new IDs at the end. Use `removed` for inherited IDs to omit, `enabled: false` to retain an inactive row and `clear: true` to start without any inherited rows, even after upgrades. An empty override list alone inherits the base. Optional `order` records changed precedence by ID.

The optional `mouse` array uses the same row format and its own IDs, `mouse_removed`, `mouse_clear` and `mouse_order`. Use press gestures such as `left`, `double_left`, `right` or `double_right` with optional modifiers and a `when` condition. A target-local command such as `note.create_at_pointer` takes no arguments. Physical keys and Tap-Hold apply only to keyboard rows.

Omit `mouse` to inherit the base gestures. If the entire chain has no mouse definition, switching keeps the current mouse selection. An explicit `"mouse":[]` clears inherited gestures. Velto uses the [factory mouse list](../assets/mouse.json). Velto preserves a saved `desktop.mouse_bindings` list, including an empty list. If the active preset would lose its mouse definition, choose another mouse preset before saving.
