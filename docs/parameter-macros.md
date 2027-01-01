# Parameter macros

English | [中文](parameter-macros.zh.md)

A project macro sets several base values in one edit. For example, a single slider can raise the keys from −24 to 0 dB while moving the pad from right to left. Each target keeps its own range and direction. Moving a target separately leaves the macro position unchanged.

## Set up a control in Inspector

1. Select the keys track. In **Inspector**, open **Parameter macros** and choose **Add macro**. Enter **Space** and choose **Rename**. A new control starts at 0%.
2. Choose **Bind track parameter**, then **Gain**. Set **Minimum** to −24 and **Maximum** to 0. Select the pad track, keep the same macro selected, bind **Pan** and enable **Reverse**. Leave pan at its full range of −1 to 1.
3. Drag the slider to 75%. The target rows preview −6 dB and −0.5. Release to send one edit. Losing focus during the drag cancels it. Use **Apply to targets** to reapply the current position after changing a range or editing a target separately.
4. Use **Undo** once to restore the previous position and all values changed by that edit. **Unbind** removes one mapping. **Delete macro** removes the control and all its mappings. Neither operation resets a target.

To add an eligible plug-in field, open **Plug-in devices** in **Inspector** and select **Parameters**. Beside the field, choose **Macro**, then **Bind · Space**. Keep the parameter list open to edit its range. If the field becomes unavailable, the macro retains the saved reference. Unbind it before removing the referenced instance or changing to a different mapping.

## Mapping and write rules

- Creating, binding, renaming and remapping leave target values unchanged. The macro writes only when you set its position. Existing automation stays in place. A macro accepts neither a beat read nor recording with `record_at`.
- Endpoints use the target's units and must increase. **Reverse** exchanges the start and end. Numeric values follow the target step. Choices use zero-based indices. A switch turns on at 50% or above, and a reversed switch turns on below 50%.
- Each project accepts up to 128 macros, each with up to 128 distinct targets. Use bounded, readable, writable, undoable controls. Macros cannot target other macros, window controls or structured values.
- [Track edit groups](track-groups.md) still apply. Bind one member per linked gain or pan when you want to preserve the relative mix. If the group moves a target away from its requested value, or any member exceeds its limits, the whole edit fails.
- A plug-in mapping needs the current authorization for **every** instance. A saved binding cannot grant access or launch a plug-in. If the [offline CC table](adapter-runtime.md) changes, inspect the new mapping, unbind the old target and bind the current field. A failed check or mismatched readback leaves the project and its undo and redo stacks unchanged.

## Project text and API

This example uses tracks with IDs `keys` and `pad`. Place these lines at the top level of the project. The stored position is a number from 0 to 1. The lines can precede their targets. Loading them does not apply the mapping.

```text
parameter_macro space 0.75 "Space"
macro_target space track:keys:gain -24 0 forward
macro_target space track:pad:pan -1 1 reverse
```

Read `document.project.parameter_macros` from `get`. Projects without macros omit that field. Use `query` with `entity: "parameters"` and an address filter, or call `get_parameter` with `macro:space`. The descriptor includes `macro_id`, `title` and `target_count`.

Use the latest revision for each request. This example previews a new position without writing. Change `preview_transaction` to `transaction` to commit against the same revision. Use exactly one macro operation per transaction and put the revision on the outer request only.

```json
{"op":"preview_transaction","revision":42,"edits":[{"op":"set_parameter","address":"macro:space","value":0.25}]}
```

Use `edit_parameter_macro` with `revision` and a `change` object. The macro ID stays fixed when you rename it.

| `change.action` | Other fields in `change` |
| --- | --- |
| `add`, `rename` | `id`, `name` (nonblank, one line, at most 256 UTF-8 bytes) |
| `bind` | `id`, `address`, `min`, `max`, `reverse`. For a plug-in, copy the current row's `macro_binding_id` into `binding_id`. The project line stores it after the direction. |
| `remap` | `id`, `address`, `min`, `max`, `reverse` |
| `unbind` | `id`, `address` |
| `delete` | `id` |

[Script actions](automation.md) need `project.write` for edits and `plugins.write` for plug-in targets or sends through plug-in buses. In a [managed session](collaboration.md), editing a definition requires project-wide structure access. Setting a position requires edit access for all affected tracks, including linked peers. Solo changes require project-wide access. Bound plug-in writes also require the verified desktop and the global `plugins` capability.
