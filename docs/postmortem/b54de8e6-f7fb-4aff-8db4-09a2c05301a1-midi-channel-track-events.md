# A MIDI channel edit could go unnoticed by track subscribers

English | [中文](b54de8e6-f7fb-4aff-8db4-09a2c05301a1-midi-channel-track-events.zh.md)

## Trigger and cause

Replacing only `midi_channel` in a track changed the channel used for notes in [MIDI export](../../engine/src/midi/export.rs). The [session](../../engine/src/session.rs) installed the revision and reported a project change. The [track comparison](../../engine/src/automation/events/diff.rs) skipped that field, so the track subscriber missed the edit. The [tracks query](../../engine/src/automation/context.rs) also omitted the field and rejected an explicit request for it.

## Fix

Compare the optional channel when detecting track changes. Include `midi_channel` in each track query row. It holds a channel from 1 to 16 or `null` for automatic assignment.

## Verification and limits

Static review traced the independent field from the [parser](../../engine/src/format.rs) through both projections. The [metadata regression](../../engine/src/automation/context.rs) `track_queries_and_events_follow_midi_channel_only_edits` checks setting, changing and clearing the channel. Each edit should select the expected field and report only the affected track. This regression passed on Apple silicon at `c00a5762`. Live subscriptions and MIDI file export remain unverified.
