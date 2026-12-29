# 022 · Flipping a preset misses earlier same-beat values

English | [中文](022-preset-before-values.zh.md)

## Symptoms and reproduction

Import a native controller preset with multiple messages at one beat. Flip Y or map the range, then inspect all values before committing.

## Cause and fix

The visible knot holds the last message. Earlier messages live in `midi.before`. For a direct native preset conversion (`sampled_preset: false`), apply the same value transform to those entries in order. Cropping, repeating or flipping X can require sampling. The sampled points carry no MIDI metadata.

## Checks and limits

`preset_vertical_remap_includes_earlier_messages_at_the_same_beat` checks the hidden values. Compare arrays, since a plot of only the last value can look correct.

Source · [prepare.rs](../../engine/src/session/curve_io/prepare.rs) · `f818e62`

Related cases · [021](021-midi-tick-collision.md)
