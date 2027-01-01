# Export reached the final frame before the writer flushed

English | [中文](5e090841-d5ae-455b-8c9f-4048c5c9116c-export-final-flush.zh.md)

## Trigger and cause

A buffered writer can accept the final block and return an error on its last flush. Both the direct path and the second pass in [Pcm](../../engine/src/audio/loudness.rs) stored the full frame count as soon as the writer accepted the block. A failed attempt could therefore report `written == frames` even though the destination was never published. The same symptom can also come from [rounding a partial count in the interface](cbed4e6a-2103-4197-a5a4-5a0fb1d01d88-export-percentage-rounding.md).

## Fix

[Progress](../../engine/src/audio/wav.rs) records intermediate blocks only. After `Pcm::finish`, `render_range` passes the final flush result to `finish_encoding`. If the flush fails or the worker detects cancellation, it returns before storing the full count. Any encoder that buffers data must complete all its finalization steps before reporting success here.

Encoding and publication remain separate. The worker still synchronizes the temporary output, verifies the processors and checks cancellation before attempting publication without overwriting another file. The [queue](../../engine/src/exports.rs) confirms publication with `completed`.

## Verification and limits

In the [progress regression](../../engine/src/audio/loudness/tests.rs), `loudness_final_count_requires_successful_flush_and_no_cancellation` supplies integer counts and a failed flush result. Check that the prior count survives the error, cancellation blocks publication and a successful flush can report the total while cancellation is still possible. The direct and two-pass PCM tests also check the count before finalization.

The count regression passed by exact name on Windows. Static inspection confirmed both paths use the same counter and that an error exits before publication. The PCM tests were compiled and listed only. Real audio, encoder failures, disk errors and publication races remain unverified.
