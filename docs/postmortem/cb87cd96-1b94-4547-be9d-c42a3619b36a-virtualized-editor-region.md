# Keep virtualized editor regions inside the Studio viewport

English | [中文](cb87cd96-1b94-4547-be9d-c42a3619b36a-virtualized-editor-region.zh.md)

## Trigger and evidence

After the [VST3 DPI correction](fef92d5a-322a-4c0e-8c6d-18e78c335614-vst3-view-dpi.md) in `e3d61cd7`, Analog Lab V responded at its visible controls. At 144 DPI its 1280 × 886 logical client occupied 1920 × 1329 physical pixels. The worker passed a physical 1872 × 1085 rectangle to `SetWindowRgn`. Reading it back with `GetWindowRgn` and `GetRgnBox` yielded 2808 × 1628. The editor intercepted hits on the Studio scrollbar at (1893, 615) and below the Studio client at (1500, 1330).

## Cause and fix

Windows scaled the region of the 96-DPI window again. In `12dc2e1c`, [placement](../../engine/src/plugins/host/worker/placement.rs) measures the same verified client in the worker and window contexts. The [geometry policy](../../engine/src/plugins/host/worker/surface.rs) keeps the desktop origin, scroll offsets and intersections in physical pixels. It rounds the final visible edges inward and the [occlusion holes](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.md) outward in window units. The example requires a 1248 × 723 region. Before showing the [direct window](../../engine/src/plugins/host/worker/direct.rs), the worker subtracts the allowed physical region from the scaled readback. Any excess rejects placement.

The [texture relay](../../engine/src/plugins/host/worker/relay.rs) uses the same dimensions to convert physical pixel centers for hit testing, including signed positions during capture. Mouse messages use the receiving child's client origin. Wheel messages retain screen coordinates. Key events bypass the conversion. The worker restores its thread context before dispatch. An unsafe conversion cancels the batch and uses the existing External recovery path. Foreign windows and other UI threads stay ineligible.

## Verification and limits

The [direct region tests](../../engine/src/plugins/host/worker/surface.rs) cover fractional edges, thin holes, scroll offsets, negative monitor origins and identity scaling. The [silent relay tests](../../engine/src/plugins/host/worker/input_policy/tests.rs) cover child selection, captured dragging, both wheel axes and keyboard focus. Targeted formatting and whitespace checks passed.

Pending Windows checks include reading the physical region after scrolling, confirming that scrollbar, overlay and outside points miss the editor, dragging the visible knob, and checking that External removes the region. Live CPU and GPU texture input and mixed-DPI monitor moves remain unverified.
