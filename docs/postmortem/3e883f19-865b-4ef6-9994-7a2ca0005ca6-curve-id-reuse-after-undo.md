# Reimport or bake collides with a source retained after undo

English | [中文](3e883f19-865b-4ef6-9994-7a2ca0005ca6-curve-id-reuse-after-undo.zh.md)

## Symptoms and reproduction

Undo an import, then import the same controller data again. The first sources disappear from project text but remain reusable in the resource pool. Baking could also reuse a retained ID.

## Cause and fix

Checking only active IDs permits a new object to claim a retained identity. Include retained curve sources when allocating IDs. Reject collisions at commit even if a client proposed a name earlier.

## Checks and limits

`add_controls_chases_start_filters_channels_and_undo_restores_exact_text` checks three reserved IDs before and after undo and six after reimport. Also run `chain_order_bypass_preset_copy_detach_and_bake_round_trip`. These checks cover identity and text history. They do not exercise playback.

Source · [resources.rs](../../engine/src/session/resources.rs) · `2395eed` · `eb04ab9`

Related cases · [Mixed tracks report Missing pattern definition](a33e368d-0726-440a-9df8-01db2a017377-media-missing-pattern.md) · [Undo stops advancing after a manual purge](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.md)
