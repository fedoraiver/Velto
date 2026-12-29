# A shared instrument return duplicates an existing send

English | [中文](2ec4b68c-4e20-4172-ab11-9e31fc4d0b6e-duplicate-instrument-return.zh.md)

## Symptoms and reproduction

A user send can connect the same output and destination as an automatically managed part return. Removing or duplicating it changes routing the user owns.

## Cause and fix

Validate the whole part map against existing sends before publication. Refuse collisions and retain unrelated routes and sidechains. MIDI channel selection is independent from the selected output bus.

## Checks and limits

`instrument_parts_never_claim_or_double_existing_sends` checks the conflict. `tools/instrument_parts_tests.py` checks output 16 and rejects 17 with synthetic module metadata. An outer wrapper must expose the requested buses. No real FL Studio compatibility or signal routing was measured.

Source · [tests.rs](../../engine/src/session/plugin_history/tests.rs) · `8a4304f` · `7b266ff`

Related cases · [Inserting the first instrument retires running effects](e88da53d-e49d-468f-b0ba-9fbc063484aa-effect-group-shift.md)
