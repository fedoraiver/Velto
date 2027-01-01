# Dry audio lost its delay when a plug-in fragment could not be prepared

English | [中文](1beee527-8e69-47f2-8753-31019bca6533-host-fragment-fallback.zh.md)

## How the dry path fell out of step

A worker can process a block in several fragments. If [fragment preparation](../../engine/src/audio/graph/hosted.rs) returned zero frames after a successful submission, the graph retired the worker and returned immediately. The instrument path silenced the remaining frames. The effect path left the unsubmitted input in place, so the dry signal could arrive early and its delay line would skip those frames.

If the changes do not fit in a packet, the graph retries with at most eight frames, the limit set by the [automation scheduler](../../engine/src/plugins/host/schedule.rs). With up to 32 lanes and one change per lane per frame, the retry fits the [256 changes per packet](../../engine/src/plugins/host/shared.rs). We found the faulty exit by inspection. We have no evidence that a valid project caused that retry to fail.

## Advance each frame once

For a valid fragment, copy the input into the worker packet before applying the effect’s fallback delay. Keep this delay line moving even when the worker returns all the requested frames. A reply replaces only the output it supplies. If preparation fails, pass only the remaining frames through the [delay line](../../engine/src/audio/graph.rs). Reprocessing the whole block would advance the submitted prefix twice. Instruments still fall back to silence.

Use the group total from the [host plan](../../engine/src/plugins/host/plan.rs) once. It already includes the [pipeline delay](9577d98c-8961-4ef0-891f-fdabb0772ef5-host-pipeline-delay.md). At a sidechain join, [routing](../../protocol/src/routing.rs) aligns the main input and the keys before applying the slot delay. Auxiliary outputs leave at that slot, so later inserts on the strip add no delay to those outputs.

## Verification and limits

On Windows x64, 18 engine tests and eight protocol tests passed, including four new cases selected by `route_pdc`. The [fragment and group tests](../../engine/src/audio/graph/hosted/route_pdc.rs) use a negative zero to mark frame index 2 in a 23-frame block. After preparing seven frames, the test passes zero as the next fragment length. The worker input retains the marker at index 2. With an 11-frame delay, the dry output contains it only at index 13. The same test verifies silence for instruments. A separate test checks alignment and delay for two groups in series, then verifies the input times of both stages in the second group.

The [routing tests](../../protocol/src/routing/vst2.rs) change which input arrives last, check parallel sends and outputs 3 and 16, and reject feedback through a muted return. These checks use synthetic plans and silence. They do not establish how a live plug-in handles latency changes or how a real device sounds during a failure.
