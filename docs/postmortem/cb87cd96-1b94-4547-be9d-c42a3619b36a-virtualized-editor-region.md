# Keep virtualized editor regions inside the Studio viewport

English | [中文](cb87cd96-1b94-4547-be9d-c42a3619b36a-virtualized-editor-region.zh.md)

## Trigger and evidence

After the [VST3 DPI correction](fef92d5a-322a-4c0e-8c6d-18e78c335614-vst3-view-dpi.md) in `e3d61cd7`, Analog Lab V responded at its visible controls. At 144 DPI its 1280 × 886 logical client occupied 1920 × 1329 physical pixels. The worker passed a physical 1872 × 1085 rectangle to `SetWindowRgn`. Reading it back with `GetWindowRgn` and `GetRgnBox` yielded 2808 × 1628. The editor intercepted hits on the Studio scrollbar at (1893, 615) and below the Studio client at (1500, 1330).

## Cause and fix

Windows scaled the region of the 96-DPI window again. In `12dc2e1c`, [placement](../../engine/src/plugins/host/worker/placement.rs) measures the same verified client in the worker and window contexts. The [geometry policy](../../engine/src/plugins/host/worker/surface.rs) keeps the desktop origin, scroll offsets and intersections in physical pixels. It rounds the final visible edges inward and the [occlusion holes](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.md) outward in window units. The example requires a 1248 × 723 region. Before showing the [direct window](../../engine/src/plugins/host/worker/direct.rs), the worker subtracts the allowed physical region from the scaled readback. Any excess rejects placement.

The [texture relay](../../engine/src/plugins/host/worker/relay.rs) uses the same dimensions to convert physical pixel centers for hit testing, including signed positions during capture. Mouse messages use the receiving child's client origin. Wheel messages retain screen coordinates. Key events bypass the conversion. The worker restores its thread context before dispatch. An unsafe conversion cancels the batch and uses the existing External recovery path. Foreign windows and other UI threads stay ineligible.

## Scrolling exposed two rounding steps

On Windows at `94a7a6e2`, the initial physical region read back as (0, 0, 1872, 1085). The right and bottom edges hit Studio. Points outside Studio missed the worker. After a knob gesture, dragging Studio's vertical scrollbar from (1893, 615) to (1893, 788) restored External. The region was cleared and the editor remained open.

An isolated hidden 96-DPI popup on a 144-DPI display reproduced two independent errors. A requested screen Y of 175 landed at 176. Even when the origin was exact, a physical interval [1, 1086) converted to [1, 724) in logical pixels and read back as [2, 1087). The old placement rejected either discrepancy. Across 12,005 horizontal and vertical scroll combinations, each axis moved by −1, 0 or +1 physical pixel relative to the request. Correcting the origin alone left 2,450 overflows. Retrying with a one-logical-pixel inset left zero. This experiment had no holes and used a separate test popup.

In `02ef6e51`, the worker accepts at most one physical pixel of origin error per scaled axis. Unscaled axes and the full client size must match exactly. It translates the viewport and holes to the measured origin before clamping, including when a scrolled window crosses screen coordinate zero. It caches the requested layout and checks the exact measured origin on subsequent passes so a stable placement keeps its drag capture. If the physical difference contains excess pixels, it retries once while hidden, shrinking the viewport and expanding holes by one logical pixel. Failed reads and any remaining excess still reject placement.

## Verification and limits

The [direct region tests](../../engine/src/plugins/host/worker/surface.rs) model all 12,005 scroll positions with nine origin offsets each. They also cover negative coordinates, holes near a clamped edge, excessive shifts and exact identity scaling. The [silent relay tests](../../engine/src/plugins/host/worker/input_policy/tests.rs) cover child selection, captured dragging, both wheel axes and keyboard focus. Targeted formatting and whitespace checks passed.

Pending checks include scrolling without a fallback, overlay hit testing, live CPU and GPU texture input, and mixed-DPI monitor moves.
