# Keep virtualized editor regions inside the Studio viewport

English | [中文](cb87cd96-1b94-4547-be9d-c42a3619b36a-virtualized-editor-region.zh.md)

## Trigger and evidence

After the [VST3 DPI correction](fef92d5a-322a-4c0e-8c6d-18e78c335614-vst3-view-dpi.md) in `e3d61cd7`, Analog Lab V responded at its visible controls. At 144 DPI its 1280 × 886 logical client occupied 1920 × 1329 physical pixels. The worker passed a physical 1872 × 1085 rectangle to `SetWindowRgn`. Reading it back with `GetWindowRgn` and `GetRgnBox` yielded 2808 × 1628. The editor intercepted hits on the Studio scrollbar at (1893, 615) and below the Studio client at (1500, 1330).

## Cause and fix

Windows scaled the region of the 96-DPI window again. In `12dc2e1c`, [placement](../../engine/src/plugins/host/worker/placement.rs) measures the same verified client in the worker and window contexts. The [geometry policy](../../engine/src/plugins/host/worker/surface.rs) keeps the desktop origin, scroll offsets and intersections in physical pixels. It rounds the final visible edges inward and the [occlusion holes](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.md) outward in window units. The example requires a 1248 × 723 region. Before showing the [direct window](../../engine/src/plugins/host/worker/direct.rs), the worker subtracts the allowed physical region from the scaled readback. Any excess rejects placement.

The [texture relay](../../engine/src/plugins/host/worker/relay.rs) uses the same dimensions to convert physical pixel centers for hit testing, including signed positions during capture. Mouse messages use the receiving child's client origin. Wheel messages retain screen coordinates. Key events bypass the conversion. The worker restores its thread context before dispatch. An unsafe conversion cancels the batch and uses the existing External recovery path. Foreign windows and other UI threads stay ineligible.

## Scrolling exposed two rounding steps

On Windows at `94a7a6e2`, the initial physical region read back as (0, 0, 1872, 1085). The right and bottom edges hit Studio. Points outside Studio missed the worker. After a knob gesture, dragging Studio's vertical scrollbar from (1893, 615) to (1893, 788) restored External. The region was cleared and the editor remained open.

A temporary probe used the `4fe98e6e` engine and `94a7a6e2` GUI. The two revisions had identical placement and clipping code. Track 8's Analog Lab V editor had a 1920 × 1329 client and a 1871 × 1084 viewport at (29, 170). Vertical offsets of 0 and 99 passed. At 243, the requested origin was (29, −73) and Windows reported (29, −74). The frame identity, ownership and size checks still passed. The exact origin check failed before the worker could build the new region, triggering External.

An isolated hidden 96-DPI popup on a 144-DPI display reproduced two independent errors. A requested screen Y of 175 landed at 176. Even when the origin was exact, a physical interval [1, 1086) converted to [1, 724) in logical pixels and read back as [2, 1087). The old placement rejected either discrepancy. Across 12,005 horizontal and vertical scroll combinations, each axis moved by −1, 0 or +1 physical pixel relative to the request. Correcting the origin alone left 2,450 overflows. Retrying with a one-logical-pixel inset left zero. This experiment had no holes and used a separate test popup.

In `02ef6e51`, the worker accepts at most one physical pixel of origin error per scaled axis. Unscaled axes and the full client size must match exactly. It translates the viewport and holes to the measured origin before clamping, including when a scrolled window crosses screen coordinate zero. It caches the requested layout and checks the exact measured origin on subsequent passes so a stable placement keeps its drag capture. If the physical difference contains excess pixels, it retries once while hidden, shrinking the viewport and expanding holes by one logical pixel. Failed reads and any remaining excess still reject placement.

## Verification and limits

On Windows at `d6cdabb0`, all five silent regressions passed in individual runs by exact name. The four [`direct_region_` tests](../../engine/src/plugins/host/worker/surface.rs) included two new cases covering 12,005 scroll positions with nine origin offsets each, holes near a clamped edge, excessive shifts and exact 1:1 placement. The [`texture_relay_virtualized_hits_drags_and_wheels_use_the_same_frame_units` test](../../engine/src/plugins/host/worker/input_policy/tests.rs) checked child selection, captured dragging, both wheel axes and keyboard focus. Targeted formatting and whitespace checks passed.

The production Windows workspace build at `d6cdabb0` ran without the temporary probe. On Track 8, the same scrollbar drag kept Analog Lab V embedded at Y = −44. Scrolling to the bottom reached Y = −74. Horizontal scrolling moved X from 29 to −18 and back. All 11 recorded placements passed clipping and inside/outside hit checks. At Y = −74, dragging the visible Brightness knob changed its value from 0.223 to 0.435. With Studio's Layout menu open, all 12 sampled points hit Studio. After it closed, the same points hit the plug-in.

Returning to the top and switching to External cleared the region. Native restored the clip. Closing the Wrapper and double-clicking to reopen kept the same host generation and restored the embedded view. MCP reported `editor_open` changing from `true` to `false` and back to `true`.

Live CPU and GPU texture input and mixed-DPI monitor moves remain unverified.
