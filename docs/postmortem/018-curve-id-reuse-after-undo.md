# 018 · Reimport or bake collides with a source retained after undo

English | [中文](018-curve-id-reuse-after-undo.zh.md)

## Symptoms and reproduction

Undo an import, then import the same controller data again. The first sources disappear from project text but remain reusable in the resource pool. Baking had the same allocation hazard.

## Cause and fix

Checking only active IDs permits a new object to claim a retained identity. Include retained curve sources when allocating IDs. Reject collisions at commit even if a client proposed a name earlier.

## Checks and limits

`add_controls_chases_start_filters_channels_and_undo_restores_exact_text` checks three reserved IDs before and after undo and six after reimport. Also run `chain_order_bypass_preset_copy_detach_and_bake_round_trip`. These checks cover identity and text history, not playback.

Source · [resources.rs](../../engine/src/session/resources.rs) · `2395eed` · `eb04ab9`

Related cases · [017](017-media-missing-pattern.md) · [019](019-purge-stuck-undo.md)
