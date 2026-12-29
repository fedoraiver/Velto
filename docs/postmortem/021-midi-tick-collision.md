# 021 · The final CC value changes after a MIDI round trip

English | [中文](021-midi-tick-collision.zh.md)

## Symptoms and reproduction

Give two controller points distinct beats that round to one tick at 480 PPQ. Make the later point carry the smaller original order. Check which value survives the tick.

## Cause and fix

Sorting by rounded tick and original wire order reversed points moved by editing. Within a tick preserve the exact beat order, then use the wire order to break genuine same-beat ties.

## Checks and limits

`controls_rounding_to_one_tick_keep_chronology_and_same_beat_wire_order` checks both cases through MIDI file metadata. No hardware timing or audible output is implied.

Source · [export.rs](../../engine/src/midi/export.rs) · `f818e62`

Related cases · [022](022-preset-before-values.md)
