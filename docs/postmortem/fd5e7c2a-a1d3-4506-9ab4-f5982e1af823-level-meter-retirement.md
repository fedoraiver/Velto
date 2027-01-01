# Replacing a plan lost its last meter report

English | [中文](fd5e7c2a-a1d3-4506-9ab4-f5982e1af823-level-meter-retirement.zh.md)

## Trigger and cause

After a status poll, a gain edit or seek can publish a new plan while the previous callback still has a block to report. Closing the output can also race the last true peak calculation. The displayed clip count or peak could stay too low without an incomplete warning.

The former [plan handoff](../../engine/src/audio/graph/levels.rs) replaced both the reader and the analysis queues at publication. That works for an instantaneous playhead position. A cumulative counter needs its last unread increment, and an interpolator can still produce a higher value while flushing its history. Replacing the queues too early could discard those measurements.

## Fix and verification

The [device](../../engine/src/audio.rs) signals retirement on adoption. The publisher also retires plans skipped by the device. The [worker](../../engine/src/audio/graph/levels/analysis.rs) drains queued blocks, flushes the [shared meter](../../engine/src/audio/loudness/meter.rs) and signals completion. The reader checks completion before taking the final snapshot. It adds only unread counts for the same project, strip and reset generation. Late reports cannot replace live RMS. Missing analysis leaves a visible incomplete flag.

Both [device shutdown](../../engine/src/session/devices.rs) and [idle release](../../engine/src/session/realtime.rs) close the stream before joining the worker and collecting final records. Reset advances the selected strip's generation in the current and retiring plans.

Static review covered both retirement signals and both shutdown paths. A metadata model checked all 495 interleavings of four ordered publication steps and two four-step polls. After a final poll, the count and completion result were present without double counting.

On Windows x64 at `83d26417`, four [state regressions](../../engine/src/audio/graph/levels/tests.rs) passed by exact name. They covered final reports, late peaks, repeated polls, deleted IDs, resets, reordering, project changes and unavailable analysis. The separate `levels_close_drains_pending_packets_and_flushes_the_interpolator` fixture compiled and was listed only. Real device closure, numerical results and sustained rapid edits under load remain unverified.

See also [missing the first overload during priming](5fa38bf3-b053-4cb4-928a-1d2d4edbe623-level-meter-priming.md).
