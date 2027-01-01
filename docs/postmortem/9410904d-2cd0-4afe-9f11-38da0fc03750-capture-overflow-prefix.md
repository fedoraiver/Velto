# A recording overflow could discard frames queued during a write

English | [中文](9410904d-2cd0-4afe-9f11-38da0fc03750-capture-overflow-prefix.zh.md)

## Failure and cause

The recording queue could fill while the control thread wrote a batch. The [capture callback](../../engine/src/audio/capture.rs) stopped adding frames to that recording at its first gap. The [take poll](../../engine/src/session/audio_recording.rs) saw the drop after processing its earlier snapshot and entered recovery without reading the queue again. It left the last continuous frames in the queue. With no frames written, recovery reported zero frames and skipped file finalization.

## Fix and verification

The producer publishes the first drop with release ordering. The [recording writer](../../engine/src/session/audio_recording/writer.rs) reads it with acquire ordering. After observing a drop, the control thread takes at most one more snapshot of that recording. It applies the same count-in, punch limits and driver overrun check to both batches. The control thread discards the affected batch because the exact frame of a driver overrun is unknown. The take still stops and follows the recovery path.

On Windows, [the simulated writer tests](../../engine/src/session/audio_recording/tests.rs) injected nine more frames and a drop after the snapshot. Before the fix, the empty snapshot kept zero frames. After the fix, `overflow_after_snapshot_preserves_the_entire_pre_gap_prefix` kept 9 and 26 frames for initial batches of 0 and 17. In `overflow_tail_is_rejected_when_the_driver_overruns_between_snapshots`, only the first 17 frames were kept. Both tests passed without an audio device.

The tests control the order of events. Hardware timing, driver errors after punch-out and recovery from an interrupted file write remain unverified.
