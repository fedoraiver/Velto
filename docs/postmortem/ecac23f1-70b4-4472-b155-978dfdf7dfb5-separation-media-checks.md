# Separation must use the current clip processing path

English | [中文](ecac23f1-70b4-4472-b155-978dfdf7dfb5-separation-media-checks.zh.md)

## Trigger and cause

The first test build that combined [stem separation](../separation.md) with pitch, stretch and warp support failed with Rust error `E0432`. The [handoff input](../../engine/src/audio/separation.rs) imported `Requirements`, which used to reject edits that the old playback path could not process. The [clip processor](../../engine/src/audio/media/process.rs) already handles those edits, and the media module had removed the old check.

## Correction

Remove the stale import and call. The input still requires the current load, fingerprint, media declaration and a bounded frame range. A muted region or any ARA binding still blocks the handoff. The copy uses the same clip processor as other media operations.

## Verification and limits

The engine, UI and protocol compiled with locked offline dependencies on macOS arm64. The [metadata regression](../../engine/src/audio/separation.rs) `separation_edited_clip_requires_the_current_source_before_copy` passed with an empty sample buffer. It checked the selected frame range, retained edits, and rejection after a generation or fingerprint change or muting. The [placement test](../../engine/src/session/media/separation/tests.rs) `separation_uses_current_placements_and_reserves_retained_origins` also passed. Frozen and inactive placements reserve their IDs and cannot be selected for import.

These checks stopped before copying. They did not decode input, measure sound, render a file, run UVR6 or open a window.
