# 016 · Dragging a folded chord changes its visible spacing

English | [中文](016-folded-chord-drag.zh.md)

## Symptoms and reproduction

Select notes separated by unequal scale steps and drag them one visible row together. A shared semitone delta can place a member on a hidden pitch.

## Cause and fix

Folded rows are a view of MIDI pitches. Translate each selected occurrence through its original visible row and the destination mapping. Group the resulting changes in one transaction. Keep label changes independent of pitch identity.

## Checks and limits

`folded_chord_drag_uses_one_transaction_for_different_semitone_steps` checked unequal pitch offsets. Test boundary pitches and exempt keyswitches as separate cases. The checks used note metadata only.

Source · [tests.rs](../../ui/src/arrangement/piano/scale/tests.rs) · `f72e568` · `7654cda`

Related cases · [014](014-roll-delete-target.md) · [015](015-free-draw-grid-floor.md)
