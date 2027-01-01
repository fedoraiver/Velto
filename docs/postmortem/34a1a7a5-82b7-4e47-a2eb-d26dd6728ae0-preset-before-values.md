# Flipping a preset misses earlier same-beat values

English | [中文](34a1a7a5-82b7-4e47-a2eb-d26dd6728ae0-preset-before-values.zh.md)

## Symptoms and reproduction

Import a native controller preset with multiple messages at one beat. Flip Y or map the range, then inspect all values before committing.

## Cause and fix

The visible knot holds the last message. The `midi.before` field holds the earlier messages. For a direct native preset conversion (`sampled_preset: false`), apply the same value transform to those entries in order. Cropping, repeating or flipping X can require sampling. The sampled points carry no MIDI metadata.

## Checks and limits

`preset_vertical_remap_includes_earlier_messages_at_the_same_beat` checks the hidden values. Compare arrays, since a plot of only the last value can look correct.

Source · [prepare.rs](../../engine/src/session/curve_io/prepare.rs) · `f818e62`

Related cases · [The final CC value changes after a MIDI round trip](229b565a-773e-4997-b024-662a4bb1dfa5-midi-tick-collision.md)
