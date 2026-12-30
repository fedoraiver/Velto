# A Wrapper opens at the wrong client size

English | [中文](849dd341-9616-4ee2-840d-37d14e6305a9-wrapper-client-size.zh.md)

## Symptoms and reproduction

Open a fixed-size editor in a floating Wrapper, resize the Wrapper and reopen the editor. Repeat at a different display scale. A small saved rectangle could cut off controls. A large rectangle could leave empty space. Measure the client separately from the title, toolbar and window frame.

## Cause and fix

The desktop started with a saved rectangle or a 640 × 440 point default. The worker used the visible slot as a resize request, even before the desktop knew the editor's actual size. The status reply supplied no client dimensions. A clipped view had no way to expose its lower or right edge.

The [worker](../../engine/src/plugins/host/worker/placement.rs) measures the live client with `GetClientRect` before clipping. The [protocol](../../protocol/src/editor_surface.rs) separates the complete size from the visible rectangle and its scroll offsets. The [session](../../engine/src/session/plugin_editor.rs) returns `editor_metrics` for the matching instance and generation. The [desktop cache](../../ui/src/plugins/hosts.rs) checks the revision and generation before updating a row.

On each open, the [floating frame](../../ui/src/wrapper/frame.rs) converts the client from pixels to points once and adds frame margins, the title and the measured controls. It measures again after toolbar wrapping, native size changes or a DPI change. Manual sizing remains possible and shared dock extents stay intact. When space is short the [viewport](../../ui/src/wrapper/native.rs) reserves space for scrollbars. The [placement calculation](../../engine/src/plugins/host/worker/surface.rs) shifts the full popup and clips both paint and hit testing to the visible area.

## Checks and limits

- [Frame simulations](../../ui/src/wrapper/frame/tests.rs) cover reopening, DPI, toolbar wrapping, manual resizing and a smaller workspace. [Viewport simulation](../../ui/src/wrapper/native.rs) checks both scroll offsets and scrollbar clearance.
- [Worker simulation](../../engine/src/plugins/host/worker/surface.rs) · `scrolling_moves_the_full_popup_and_clips_in_client_pixels` checks negative monitor coordinates and stale offsets after a client shrinks. [IPC simulation](../../engine/src/plugins/host/ipc/tests.rs) checks that measurements require an approved open view.

Static inspection traced client dimensions from the worker to the floating frame. Targeted formatting and whitespace checks passed. The simulations were added for the integrated build and were not run here. Real Windows sizing, pointer hit testing and changes between displays remain unverified.

Related cases · [Native editors cannot follow independent Wrapper zoom](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.md) · [Floating panels keep their old title bar position after layout restore](1c961ee9-bd8e-4a4a-a839-9c27cafa9ad2-cached-title-position.md)
