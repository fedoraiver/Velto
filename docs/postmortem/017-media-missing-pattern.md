# 017 · Mixed tracks report Missing pattern definition

English | [中文](017-media-missing-pattern.zh.md)

## Symptoms and reproduction

A media edit failed in the JavaScript integration even though every MIDI pattern existed. Query the references of a real pattern in a track containing both kinds of clips.

## Cause and fix

A walk over clip placements treated a media instance as a pattern user. Branch on the source kind before looking up definitions. Continue reporting genuinely missing patterns.

## Checks and limits

`pattern_users_exclude_media_in_mixed_tracks` expects exactly two users of `pattern:phrase` and excludes `keys:take`. This isolates reference counting with project text, without decoding the media.

Source · [media_tests.rs](../../engine/src/edit/media_tests.rs) · `e87a723`

Related cases · [018](018-curve-id-reuse-after-undo.md)
