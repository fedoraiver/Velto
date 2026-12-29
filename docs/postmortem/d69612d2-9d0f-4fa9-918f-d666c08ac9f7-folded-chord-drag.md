# Dragging a folded chord changes its visible spacing

English | [中文](d69612d2-9d0f-4fa9-918f-d666c08ac9f7-folded-chord-drag.zh.md)

## Symptoms and reproduction

Select notes separated by unequal scale steps and drag them one visible row together. A shared semitone delta can place a member on a hidden pitch.

## Cause and fix

Folded rows are a view of MIDI pitches. Translate each selected occurrence through its original visible row and the destination mapping. Group the resulting changes in one transaction. Keep label changes independent of pitch identity.

## Checks and limits

`folded_chord_drag_uses_one_transaction_for_different_semitone_steps` checked unequal pitch offsets. Test boundary pitches and exempt keyswitches as separate cases. The checks used note metadata only.

Source · [tests.rs](../../ui/src/arrangement/piano/scale/tests.rs) · `f72e568` · `7654cda`

Related cases · [A roll click acts on the wrong note or editor](fc6c38a2-de85-4b02-b158-8989434a8a2d-roll-delete-target.md) · [Free drawing still enforces a grid-sized minimum](87716eb9-4ebf-4d8c-a545-18d0f5adf6e3-free-draw-grid-floor.md)
