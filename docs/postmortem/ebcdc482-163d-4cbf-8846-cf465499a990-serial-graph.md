# Independent channels run one after another

English | [中文](ebcdc482-163d-4cbf-8846-cf465499a990-serial-graph.zh.md)

## Symptom and cause

Two independent tracks feeding the same bus could never overlap in the old `SerialSchedule`. A topological order identified which source had to finish first, but each channel immediately added its outputs to shared destination buffers. Concurrent writers would race. Even summing in completion order would change floating-point addition order. Task 086 requested parallel execution. No playback failure or measured speedup motivated the change.

## Correction

In [dependencies.rs](../../engine/src/audio/graph/dependencies.rs), compute levels from enabled edges and separately record each destination's inputs in the original source and edge order. Include sidechain inputs and instrument returns. In [schedule.rs](../../engine/src/audio/graph/schedule.rs), let the caller gather each destination's inputs before its level runs. Gather the master last, also in the original order. See `8583614` and `f6202ea`.

The device can recompute a late helper's private, replayable work. Never retry a live event, a delay update or a plug-in exchange. A completed batch from an earlier dispatch can supply scratch storage only. Export can lend a whole channel to a [worker](../../engine/src/audio/graph/lane.rs) and wait to take it back.

See [Retiring a preview plan can propagate a helper panic](f2945e2d-2d75-4b5e-af0a-aea7d8dc9daa-preview-helper-panic.md) for the failure path when a helper exits during a job.

## Regression and limits

The metadata and worker checks passed. Keep `joins_and_master_keep_serial_order_and_parallel_edges` for interleaved levels, `fork_overlaps_owner_and_export_adopts_each_branch_once` for concurrency and `late_result_is_discarded_across_two_device_passes_and_lane_reuse` for a deliberately stalled helper. These tests use indices and synthetic jobs. They do not establish sample equality, callback timing or export throughput. Audio, plug-ins and devices were not exercised.
