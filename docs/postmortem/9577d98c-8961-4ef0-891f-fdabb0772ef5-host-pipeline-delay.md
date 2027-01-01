# Fixed pipeline delay accumulated across plug-in workers

English | [中文](9577d98c-8961-4ef0-891f-fdabb0772ef5-host-pipeline-delay.zh.md)

## Symptom and cause

At 48 kHz, the previous live plan reserved 1,024 frames per worker group regardless of sample rate. Three groups in series added 3,072 frames (64 ms) before the plug-ins’ own delays. A single constant also set the threshold for retiring a worker after incomplete replies. Halving that constant alone would have halved the tolerance for missing output.

## Separate the deadline from the failure threshold

The [live endpoint](../../engine/src/plugins/host/shared.rs) rounds the sample rate divided by 12,000 Hz up to a whole number of 128-frame blocks, with a minimum of four and a maximum of eight. The [host plan](../../engine/src/plugins/host/plan.rs) assigns the sum of native delays plus one pipeline delay to the first occupied insert and zero to subsequent inserts in the group. The [stage clock](../../engine/src/plugins/host/schedule.rs) adds only the native delays of preceding stages within the group. Offline processing keeps the native delays and adds zero pipeline frames.

Count only missing frames that were already due. Across successive incomplete exchanges, 4,096 missing frames retire the worker. A complete exchange resets only this running count. The [host report](../../engine/src/plugins/host/mod.rs) shows cumulative `late_output_frames` for the generation while the group appears in `hosts[]`. The `failed[]` entry omits this counter. Losing an input request can lose a note release and retires the worker immediately. The [compact bus layout](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.md) keeps 256 packet slots in each direction.

## Verification and limits

On Windows x64, all five `host_pipeline_` tests passed. The [group tests](../../engine/src/plugins/host/tests.rs) cover sample-rate boundaries and the combined insert budget. The [packet tests](../../engine/src/plugins/host/shared/timing_tests.rs) cover a deadline inside a fragment, recovery during a reply, the 4,095 to 4,096 frame boundary and a full input queue. The [graph tests](../../engine/src/audio/graph/hosted/route_pdc.rs) check serial groups and fallback alignment.

Frame budgets do not guarantee scheduling time. A single [device callback](../../engine/src/audio.rs) can submit several blocks in a burst. Very short loops also split blocks into small packets. At 96 kHz, one-frame fragments would require 1,024 requests before the first output is due, more than the two [rings](../../engine/src/plugins/host/shared/ring.rs) and pending packets can hold. This is a capacity calculation. Device timing under load, very short loops with real workers and vendor processing remain unmeasured.
