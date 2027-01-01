# Independent channels run one after another

English | [中文](ebcdc482-163d-4cbf-8846-cf465499a990-serial-graph.zh.md)

## Symptom and cause

Two independent tracks feeding the same bus could never overlap in the old `SerialSchedule`. A topological order identified which source had to finish first, but each channel immediately added its outputs to shared destination buffers. Concurrent writers would race. Even summing in completion order would change floating-point addition order. Task 086 requested parallel execution. No playback failure or measured speedup motivated the change.

## Correction

In [dependencies.rs](../../engine/src/audio/graph/dependencies.rs), compute levels from enabled edges and separately record each destination's inputs in the original source and edge order. Include sidechain inputs and instrument returns. In [schedule.rs](../../engine/src/audio/graph/schedule.rs), let the caller gather each destination's inputs before its level runs. Gather the master last, also in the original order. See `8583614` and `f6202ea`.

The device can recompute a late helper's private, replayable work. Never retry a live event, a delay update or a plug-in exchange. A completed batch from an earlier dispatch can supply scratch storage only. Export can assign a whole channel to a [worker](../../engine/src/audio/graph/lane.rs) and wait for the worker to return it.

See [Retiring a preview plan can propagate a helper panic](f2945e2d-2d75-4b5e-af0a-aea7d8dc9daa-preview-helper-panic.md) for the failure path when a helper exits during a job.

## Regression and limits

The metadata and worker checks passed. Keep `joins_and_master_keep_serial_order_and_parallel_edges` for interleaved levels, `fork_overlaps_owner_and_export_adopts_each_branch_once` for concurrency and `late_result_is_discarded_across_two_device_passes_and_lane_reuse` for a deliberately stalled helper. These tests use indices and synthetic jobs. They do not establish sample equality, callback timing or export throughput. Audio, plug-ins and devices were not exercised.

## Late preview batches

Previously, a single missed poll made the callback repeat an entire batch even if the helper returned during the first retry. In `c667869a`, the callback began reclaiming one job at a time from the end. Before each job the helper checks how many jobs it may process. The callback lowers this limit with each claim. The helper can still finish overlapping work, even the entire batch. The callback accepts only the unclaimed prefix, including its timing data. A result left in the queue until the next dispatch supplies scratch space only. Since `6e404208`, the scheduler checks [whether media can be processed again](../../engine/src/audio/media.rs) when compiling a preview plan. Even paged media can be read again without advancing the shared playback window.

The old late-result test consumed the queued batch before reuse. In the [scheduler tests](../../engine/src/audio/graph/schedule/tests.rs), `preview_reuses_a_queued_late_result_only_as_scratch` delays publication until the simulated callback has reclaimed every job. A FIFO acknowledgement leaves the result queued for the next preview. Across 32 passes the test checks that each batch gets a fresh generation and no stale job is adopted. The [lane tests](../../engine/src/audio/graph/lane.rs) also release a helper between polls to verify partial reclamation. On Windows x64, all 25 checks for lanes, scheduling, dependencies, load metering and media pages passed with one and four test threads. These checks leave actual callback deadlines, speedup and sample equality unverified.
