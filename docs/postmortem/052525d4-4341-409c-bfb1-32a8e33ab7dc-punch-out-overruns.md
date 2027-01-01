# A late driver overrun discarded the end of a take

English | [中文](052525d4-4341-409c-bfb1-32a8e33ab7dc-punch-out-overruns.zh.md)

## Symptom and cause

The callback had accepted the entire punch range. An overrun on the still-armed input before the next control poll invalidated the queued tail. The frame limit belonged to the take, but the overrun check still used the live stream counter. It also sampled the starting counter before file and queue setup.

## Correction

[Capture](../../engine/src/audio/capture.rs) samples the starting counter when publishing the subscription and the final counter when accepting its last block. The existing timing report carries that cutoff before any frames from the final block enter the queue. [Take processing](../../engine/src/session/audio_recording.rs) snapshots the queue, reads the live counter, then prefers a published cutoff. An overrun inside the window still rejects the uncertain batch. Keep the independent queue-drop counter and both bounded reads of the continuous prefix.

## Verification and limits

On macOS arm64, `capture_span_uses_callback_starts_and_excludes_frames_after_punch_out` and [`punch_out_excludes_only_overruns_after_the_last_accepted_block`](../../engine/src/session/audio_recording/tests.rs) passed with synthetic timestamps and counters. The tests retained the complete tail after cutoff and only the prior 17 frames for an in-window overrun or a changed counter without a cutoff. Both overflow snapshot regressions passed. Live driver ordering and concurrent manual stop remain untested.
