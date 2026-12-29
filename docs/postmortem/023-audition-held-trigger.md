# 023 · A held audition can release the wrong note after a context change

English | [中文](023-audition-held-trigger.zh.md)

## Symptoms and reproduction

Hold one key, slide across another and switch tracks or blur the window. Capture simulated note events with the original destination, trigger and connection epoch.

## Cause and fix

A release derived from current selection can target a different instance. Release the recorded trigger before the next attack and clear it on invalidation. Exclude the audition source from takes. Fixed key velocity was a user requirement. Horizontal position affects key hit testing only.

## Checks and limits

`piano_slide_releases_each_trigger_before_the_next_attack` and `piano_key_presses_have_constant_velocity_and_no_edit` check events and edit isolation. No hardware MIDI or instrument sound was tested.

Source · [piano.rs](../../ui/src/keyboard/tests/piano.rs) · `5f3f9a4` · `3643f41`

Related cases · [024](024-late-take-status.md)
