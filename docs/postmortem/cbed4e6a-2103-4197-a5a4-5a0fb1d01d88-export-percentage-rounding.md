# Partial export counts appeared as 100% in the queue and status bar

English | [中文](cbed4e6a-2103-4197-a5a4-5a0fb1d01d88-export-percentage-rounding.zh.md)

## Trigger and cause

At 999 of 1,000 frames, rounding to the nearest whole percentage shows 100%. For long files, converting both counts to `f32` can also erase a one-frame difference before division. This affected the [queue](../../ui/src/exports.rs) and the [status bar](../../ui/src/workbench.rs) even when the engine's count was correct. Check the separate [writer flush failure](5e090841-d5ae-455b-8c9f-4048c5c9116c-export-final-flush.md) if the count itself already equals the total.

## Fix

Both views now call `progress_percent`. It widens the counts before multiplication and uses integer division. A zero total displays 0%. An incomplete count displays at most 99%. The queue uses the same value for the bar and its label. A full count indicates that encoding finished. Check `state` for publication.

## Verification and limits

The [integer regression](../../ui/src/exports.rs) `loudness_progress_never_rounds_incomplete_counts_to_full` covers zero, a quarter, the rounding threshold, large values that lose precision in `f32` and the largest `u64`. The [headless input helper](../../ui/src/live_tests.rs) clears texture changes before inspecting controls as described in [An egui input test aborts after its assertions](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md).

The integer regression and the headless `loudness_controls_only_submit_enabled_options_and_remember_disabled_values` test passed by exact name on Windows. Static inspection confirmed both views use the same function. Native windows, GPU rendering and live export progress remain unverified.
