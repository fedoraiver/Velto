# Onset positions could imply that reverse automation was applied

English | [中文](d9d19435-f1a4-4b14-8af5-fc38d6c90d20-onset-reverse-automation.zh.md)

## Trigger and cause

Take a one-second forward clip with a direction lane that reverses the whole clip. A source boundary at 0.25 seconds maps to 0.75 seconds in reverse. The [marker mapping](../../engine/src/session/media/transients.rs) uses the clip's static direction and reports 0.25 seconds. The [playback map](../../engine/src/audio/media/process.rs) can switch direction over time. Without a warning, a precise seek target could imply alignment with the processed sound.

## Correction

Detection still reads the prepared source in a single direction. The [page](../../protocol/src/media/transients.rs) sets `reverse_automation_ignored` when a curve targets this clip's reverse parameter. The [review controls](../../ui/src/arrangement/transients/controls.rs) retain the warning alongside preview and accepted positions, including after a seek. Static reverse alone does not trigger it. Accepting positions keeps local markers without changing playback or splitting the clip.

## Verification and limits

The [metadata regression](../../engine/src/session/media/transients/tests.rs) passed for static reverse, a matching direction lane, a different clip and a gain lane. The [headless warning check](../../ui/src/arrangement/transients/tests.rs) inspects the label and the emitted seek request. Its first run dropped an unused egui texture update. The fixture now clears that update before inspecting the frame, following [the headless frame ownership fix](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md). On rerun, `transient_reverse_warning_stays_visible_through_acceptance_and_seek` passed before acceptance, after acceptance and after the seek request. Audio analysis, audible alignment and processed playback remain unverified.
