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

Each stage has an ID unique within its chain. Reorder the array and change `enabled` to move or bypass stages. Use `set_chain` with an empty array to remove them. An instance can also include `chain` when created. Use `query` with `curve_instances` or `curve_presets` to read the stages. Empty instance chains may be omitted.

- `linked_copy` takes the original `id`, fresh `instance` and `transform` IDs and a new project `start`. The copy shares the input source and has its own stages. Use `update_instance` in the same batch to adjust its target or duration.
- `detach` takes `id` and a new `source` ID. It copies the input and keeps the chain. `bake` takes the same fields, copies the effective shape and clears the chain. Both keep the instance and mapping IDs and leave the original source available.
- `save_preset` copies a nonempty chain from `id` to a new `preset` ID. `apply_preset` copies it to `id`. Subsequent edits are independent. `delete_preset` takes only `preset`.

## Stage parameters

| Operation | Field | Range | Effect |
| --- | --- | --- | --- |
| `loop` | `cycles` | 2–256 | Fit whole cycles inside the instance. The next cycle owns each seam. The final endpoint belongs to the last cycle. |
| `offset` | `amount` | −1–1 | Add to normalized values. |
| `invert` | — | — | Map each value to `1 − y`. |
| `strength` | `factor` | 0–8 | Multiply normalized values. |
| `smooth` | `amount` | 0–1 | Move interior knots toward the mean of their two neighbors in one pass. |
| `quantize_time` | `beats` | 1e-9–131072 | Snap local positions to a project-beat grid relative to the instance start. Pin zero and the source end. Keep relative handle times. |
| `quantize_value` | `step` | 1e-9–1 | Snap normalized values to multiples of the step. |

Stages act in order on the source knots before native mapping. Value operations include handles, incoming limits and switch states, clamping each result to 0–1. Time collisions and indistinguishable project beats reject the batch. Each chain holds up to 16 stages including bypassed ones. A project can store 128 presets. Each transformed shape fits 20,000 points, with up to 80,000 transformed points across active chains. Baking and detaching also count toward the existing 20,000 stored point limit including track automation.
