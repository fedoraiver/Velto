# Export events omitted the requested loudness settings

English | [中文](00a77967-e904-4a54-8780-9403bedf07a6-export-event-loudness.zh.md)

## Trigger and cause

When a batch specified loudness, automation clients could receive the same export metadata as for a batch with loudness disabled. The [event builder](../../engine/src/automation/events.rs) copied the realtime flag and input track but never received the optional settings stored on the batch and job. This omission was independent of [how the realtime writer handles captured blocks](c3c32edc-d293-4258-a590-ffb541316397-realtime-export-loudness.md).

## Correction

Use the batch settings at submission and the stored job settings at retry and on state changes. Include `loudness` only when present. The [settings type](../../protocol/src/loudness.rs) omits unset fields. Preserve the realtime input track ID. Do not copy the whole job into the event, since the job also contains private paths.

## Verification and limits

Both [metadata tests](../../engine/src/automation/events/tests.rs) passed on macOS arm64. `realtime_export_job_and_event_metadata_preserve_track_only` checked the original payloads with loudness disabled. `export_metadata_keeps_loudness_and_realtime_input_without_private_paths` compared exact objects for loudness alone and for a serialized realtime job with a monitored track. Source inspection covered all three call sites. No client connected and no export ran.
