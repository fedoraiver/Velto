# Realtime export could skip the requested loudness adjustment

English | [中文](c3c32edc-d293-4258-a590-ffb541316397-realtime-export-loudness.zh.md)

## Trigger and cause

A batch can request realtime capture and a loudness target or true peak ceiling together. During integration, source inspection showed that the [realtime writer](../../engine/src/audio/realtime_export/writer.rs) passed captured blocks straight to the file format writer. The queue retained the settings, but only the ordinary writer passed samples through [Pcm](../../engine/src/audio/loudness.rs). The realtime file could therefore ignore the request even when the dialog showed it correctly.

## Correction

Create one `Pcm` per output before starting capture. Pass the complete frame count, including the tail. The device still supplies the clock. The worker drains the captured blocks once and writes through the existing file header and block writer. With loudness disabled, the blocks pass through unchanged. With it enabled, the worker uses its private scratch file for the second pass.

Finish `Pcm`, check the final flush and file sync, then recheck the hosts and capture. The [ordinary writer’s flush check](5e090841-d5ae-455b-8c9f-4048c5c9116c-export-final-flush.md) can set the full count too early for realtime jobs. Keep the count below the total until the [session publishes without replacing an existing file](efef4565-3e03-423f-a155-a301fa3aad7a-realtime-export-publication.md). Freeze and clip consolidation still reject loudness settings. [Event metadata](00a77967-e904-4a54-8780-9403bedf07a6-export-event-loudness.md) needs a separate check.

## Verification and limits

On macOS arm64 the locked offline test build passed. The [batch test](../../engine/src/exports/tests.rs) `realtime_loudness_batch_keeps_the_input_and_bounds_the_complete_tail` accepted the exact frame limit and rejected one frame more. The [headless dialog test](../../ui/src/exports.rs) `realtime_export_pointer_selects_only_the_current_monitor` preserved the selected input and explicit settings. The [progress test](../../engine/src/audio/loudness/tests.rs) `loudness_final_count_requires_successful_flush_and_no_cancellation` used counters and synthetic flush results. All three passed.

Source inspection established the order of the writer and publication checks. These tests did not capture audio, run the processor, measure loudness, start a host or publish a realtime file.
