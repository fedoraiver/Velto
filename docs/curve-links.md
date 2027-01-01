# Curve instance chains

English | [中文](curve-links.zh.md)

## Reuse one shape

Start with the [shared curve example](guide.md). Put this edit in `preview_transaction.edits` with the current outer revision. Send the same transaction to commit it as one undo step. A direct `edit_curves` call takes its own `revision`. In a script use `tx.edit_curves(changes)` with `project.write`. Reading the project and sampling require `project.read`.

```json
{"op":"edit_curves","changes":[
  {"action":"set_chain","id":"expr","chain":[
    {"id":"twice","enabled":true,"effect":{"op":"loop","cycles":2}},
    {"id":"flip","enabled":false,"effect":{"op":"invert"}},
    {"id":"depth","enabled":true,"effect":{"op":"strength","factor":0.5}}
  ]},
  {"action":"save_preset","id":"expr","preset":"pulse"}
]}
```

This changes only the expression lane. At beat 5, `sample_curve` for `midi:keys:1:cc:11` returns 45 at the start of cycle two. The original source, modulation and reverb stay unchanged. The equivalent project lines replace the old expression line and add a preset.

```text
curve_instance expr rise 2 6 midi:keys:1:cc:11 m2 45 125 stage twice on loop 2 stage flip off invert stage depth on strength 0.5
curve_preset pulse stage twice on loop 2 stage flip off invert stage depth on strength 0.5
```

Each stage has an ID unique within its chain. Reorder the array and change `enabled` to move or bypass stages. Use `set_chain` with an empty array to remove them. An instance can also include `chain` when created. Use `query` with `curve_instances` or `curve_presets` to read the stages. The reply may omit empty instance chains.

- `linked_copy` takes the original `id`, fresh `instance` and `transform` IDs and a new project `start`. The copy shares the input source and has its own stages. Use `update_instance` in the same batch to adjust its target or duration.
- `detach` takes `id` and a new `source` ID. It copies the input and keeps the chain. `bake` takes the same fields, copies the effective shape and clears the chain. Both keep the instance and mapping IDs and leave the original source available.
- `save_preset` copies a nonempty chain from `id` to a new `preset` ID. `apply_preset` copies it to `id`. Subsequent edits are independent. `delete_preset` takes only `preset`.

## Stage parameters

| Operation | Field | Range | Effect |
| --- | --- | --- | --- |
| `loop` | `cycles` | 2 to 256 | Fit whole cycles inside the instance. The next cycle owns each seam. The final endpoint belongs to the last cycle. |
| `offset` | `amount` | −1 to 1 | Add to normalized values. |
| `invert` | None | None | Map each value to `1 − y`. |
| `strength` | `factor` | 0 to 8 | Multiply normalized values. |
| `smooth` | `amount` | 0 to 1 | Move interior knots toward the mean of their two neighbors in one pass. |
| `quantize_time` | `beats` | 1e-9 to 131072 | Snap local positions to a project-beat grid relative to the instance start. Pin zero and the source end. Keep relative handle times. |
| `quantize_value` | `step` | 1e-9 to 1 | Snap normalized values to multiples of the step. |

Stages act in order on the source knots before native mapping. Value operations include handles, incoming limits and switch states. The engine clamps each result to the range 0 to 1. It rejects the batch if times collide or project beats become indistinguishable. Each chain holds up to 16 stages including bypassed ones. A project can store 128 presets. Each transformed shape fits 20,000 points, with up to 80,000 transformed points across active chains. Baking and detaching also count toward the existing 20,000 stored point limit including track automation.

## In the curve editor

Open **Chain** for the focused instance. Add stages, toggle checkboxes or move stages up and down. **Apply chain** commits the draft. **Bake**, **Save preset** and **Linked copy** also apply pending changes in the same undo step. Selecting a preset loads a draft. The thin line and editable points show the original input. The colored path and picker use the result. Choose **Make independent** in the **Edit** menu before drawing if other instances must stay unchanged.

For the pencil, line, Bézier and step tools, choose an operation next to the tool. Adjust spacing, radius, tension and smoothing under **Style**. These preferences persist locally. **Edit together** draws once per distinct input source in the same batch.

For the equivalent `brush` change, supply the instance `id`, `mode`, `amount` (0 to 1) and a sorted `points` array in local beats and normalized values. Use plain points without boundary overrides. The stroke includes its last point and reconnects to the next original knot. `replace` uses the drawn segments. `add`, `subtract`, `multiply`, `minimum`, `maximum` and `mix` sample both shapes at the combined knot positions and connect the results with linear or held segments. Subtraction takes the stroke away from the input. Mix interpolates from input to stroke by `amount`. `smooth` uses `amount` to smooth existing interior knots over the stroke span. Other modes ignore `amount`. Values stay between 0 and 1.

## Share one axis

Open **Share axis** in **Chain**. Choose another instance and the axis to follow. To give the expression lane independent values while following modulation timing, use the following edit on the guide example.

```json
{"op":"edit_curves","changes":[
  {"action":"detach","id":"expr","source":"response"},
  {"action":"set_link","id":"expr","link":{"driver":"mod","axis":"time"}}
]}
```

The project line adds `link time mod` or `link value mod` after the native range and before the stages. The driver supplies its original input before any stages. The follower keeps its point IDs and interpolation. `time` takes the driver's knot positions as fractions of source length. `value` takes normalized values, incoming limits and switch states. The follower then applies its own stages. Its editable input remains unchanged.

Both sources must have equal point counts, matched in order. Change counts together in one batch. A driver cannot itself follow another axis. Send `set_link` with `link: null` to restore the input, or `detach` to keep the linked shape in a new source. Unlink before removing a driver. For repeated control-thread reads, prepare each lane once with `Curves::effective_source` and pass that shape to `CurveInstance::at_effective`.

## Follow a note

Use **Follow note** in **Chain** for velocity, MIDI or mock expression. Choose an occurrence on the target track, including a specific repeat of a pattern. In the API use `bind_note` with the instance `id` and the `note_id` taken from the `id` field of a `query` row for `notes`. In project text, `note OCCURRENCE_ID` replaces the numeric start and length. The instance follows that note's onset and duration on every reload. Set `note_id` to `null` to keep its current absolute span before deleting the note or moving it to another track. A linked copy starts unbound.

For pressure or bend, use `sample_curve` with `address`, project `beat` and `note_id`. For velocity use only `address` and `note_id`. A bound instance takes priority over a global curve for that occurrence only. Other notes in the same chord retain their own values. Omit the ID on a MIDI or mock lane to read just the global curve. These reads do not send device events.

To bend one note of a chord, bind a pitch bend instance to that occurrence and match the track's MIDI channel (1 by default). The built-in instrument applies the bend to that voice alone. Other notes, later repeats and live input keep their own controls. The same rule applies to CC1, CC7, CC11, CC64 and channel pressure. A note can override one control while following the global curves for the others.

The control thread resolves links and enabled stages once per placement. It schedules the note's controls on the same project timeline as the channel controls, so seeking or looping into a note restores its current expression. The binding includes the note's written end frame. A bound CC64 below 64 releases the note there even if the channel pedal is down. At 64 or above the note stays held through that frame, up to the project end. From the next frame, sustained notes follow the current channel controls again.

The control plan and MIDI file writer both use the note's own velocity curve when present. Standard MIDI export writes global CC, pressure and bend lanes. It omits note-specific controller data because a channel message would also change the other notes in the chord. The project retains those curves.
