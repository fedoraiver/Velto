# Channel levels omitted dependencies through a detector

English | [中文](b17b7172-1d40-407f-a187-278e0a3538f3-modulation-channel-levels.zh.md)

## Trigger and cause

An upstream track feeds a detector bus. Its envelope controls a second track whose output feeds the mix bus. The scheduler delayed the mix bus until the detector and controlled fader were ready. The graph returned by `get_context` considered only audio edges, placing both buses in the same level.

## Correction

[Routing](../../protocol/src/routing.rs) retains the validated modulation plan. [Runtime compilation](../../engine/src/audio/modulation.rs) and [graph inspection](../../engine/src/audio/graph.rs) use one mapping. It filters the current required tracks before looking up and sorting their slots. This keeps an excluded track's placeholder from selecting slot zero. Empty levels stay in place for control steps. Only inspection converts the slots back to track IDs. The stable summation order and the path without modulation stay unchanged. See [Detector dependencies during stem isolation](f80a3958-830c-460f-ae5b-f32137486283-modulation-stem-detectors.md).

## Verification

[The graph metadata regression](../../engine/src/automation/context.rs) compares the reported channel IDs before and after connecting the detector, reverses the track list, and isolates the mix bus and an unrelated strip separately. It checks the level numbers and stable order without processing audio. Actual worker scheduling remains unverified.

The Windows check passed. The mix bus moved from the second to the third level in both track orders. Isolating the unrelated strip left only that channel in the first level and two empty levels.
