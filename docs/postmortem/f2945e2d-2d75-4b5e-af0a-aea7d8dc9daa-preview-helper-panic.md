# Retiring a preview plan can propagate a helper panic

English | [中文](f2945e2d-2d75-4b5e-af0a-aea7d8dc9daa-preview-helper-panic.zh.md)

## Trigger and cause

Review of `f6202ea` found a failure path in [Lane](../../engine/src/audio/graph/lane.rs). A helper panic leaves its private batch unavailable. The callback can finish locally, but replacing the plan later drops the old lane on the control thread. The original destructor resumed the helper panic there. No user project is known to trigger it.

## Correction

In `669ac00`, a failed lane stays unavailable. The panic hook reports the original failure. The destructor joins the worker and reclaims its batch without unwinding the control thread. Only an export waiting for a worker to return a channel propagates the failure. The exporter cannot safely reconstruct the channel state. See [Independent channels run one after another](ebcdc482-163d-4cbf-8846-cf465499a990-serial-graph.md) for the two scheduling paths.

## Regression and limits

The synthetic `worker_failure_reaches_export_but_preview_retirement_is_safe` test passed. It checks that a failed worker cannot accept a second job, retiring the lane returns normally and an explicit wait receives the original panic. The test uses a marker job. It does not start a device or plug-in, or verify recovery from process termination.
