# The final CC value changes after a MIDI round trip

English | [中文](229b565a-773e-4997-b024-662a4bb1dfa5-midi-tick-collision.zh.md)

## Symptoms and reproduction

Give two controller points distinct beats that round to one tick at 480 PPQ. Make the later point carry the smaller original order. Check which value survives the tick.

## Cause and fix

Sorting by rounded tick and original wire order reversed points moved by editing. Within a tick preserve the exact beat order, then use the wire order to break genuine same-beat ties.

## Checks and limits

`controls_rounding_to_one_tick_keep_chronology_and_same_beat_wire_order` checks both cases through MIDI file metadata. The test does not measure hardware timing or check audible output.

Source · [export.rs](../../engine/src/midi/export.rs) · `f818e62`

Related cases · [Flipping a preset misses earlier same-beat values](34a1a7a5-82b7-4e47-a2eb-d26dd6728ae0-preset-before-values.md)
