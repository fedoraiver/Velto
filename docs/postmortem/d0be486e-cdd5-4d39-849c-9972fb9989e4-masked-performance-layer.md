# Switching presets loses a layer or retains the old command

English | [中文](d0be486e-cdd5-4d39-849c-9972fb9989e4-masked-performance-layer.zh.md)

## Symptoms and reproduction

FL Studio assigns F9 to Mixer while the factory layout has a held drum layer. Switch to a different preset and back, checking both choices of layer precedence.

## Cause and fix

Persisting only the winning rows loses a masked layer. Carrying every previous row forward retains commands owned by the old preset. Keep layer choices separately from preset rows, resolve precedence for the preview and reuse the same result for activation.

## Checks and limits

`switching_layouts_keeps_masked_layers_but_leaves_preset_commands_behind` passed. Check a held trigger is released as its layer changes. A masked binding must remain recoverable without reviving an explicit removal.

Source · [tests.rs](../../protocol/src/keyboard/presets/tests.rs) · `d4049e1`

Related cases · [Cleared shortcuts come back after restart](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.md)
