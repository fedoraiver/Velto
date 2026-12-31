# A shared instrument return duplicates an existing send

English | [中文](2ec4b68c-4e20-4172-ab11-9e31fc4d0b6e-duplicate-instrument-return.zh.md)

## Symptoms and reproduction

A user send can connect the same output and destination as an automatically managed part return. Removing or duplicating it changes routing the user owns.

## Cause and fix

Validate the whole part map against existing sends before publication. Refuse collisions and retain unrelated routes and sidechains. MIDI channel selection is independent from the selected output bus.

## Checks and limits

`instrument_parts_never_claim_or_double_existing_sends` checks the conflict. With [sparse routing](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.md), output 17 is a valid project address. The [CLI and MCP checks](../../tools/instrument_parts_tests.py) preserve output 16 and reject output 0 and MIDI channel 17. The outer wrapper still has to expose the requested buses. This update checked the test source only. Real FL Studio compatibility and signal routing remain unverified.

Source · [tests.rs](../../engine/src/session/plugin_history/tests.rs) · `8a4304f` · `7b266ff`

Related cases · [Inserting the first instrument retires running effects](e88da53d-e49d-468f-b0ba-9fbc063484aa-effect-group-shift.md)
