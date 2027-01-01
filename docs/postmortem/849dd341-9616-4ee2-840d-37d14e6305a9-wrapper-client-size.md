# A Wrapper opens at the wrong client size

English | [中文](849dd341-9616-4ee2-840d-37d14e6305a9-wrapper-client-size.zh.md)

## Symptoms and reproduction

Open a fixed-size editor in a floating Wrapper, resize the Wrapper and reopen the editor. Repeat at a different display scale. A small saved rectangle could cut off controls. A large rectangle could leave empty space. Measure the client separately from the title, toolbar and window frame.

## Cause and fix

The desktop started with a saved rectangle or a 640 × 440 point default. The worker used the visible slot as a resize request, even before the desktop knew the editor's actual size. The status reply supplied no client dimensions. Users could not scroll a clipped view to its lower or right edge.

The [worker](../../engine/src/plugins/host/worker/placement.rs) measures the live client with `GetClientRect` before clipping. The [protocol](../../protocol/src/editor_surface.rs) separates the complete size from the visible rectangle and its scroll offsets. The [session](../../engine/src/session/plugin_editor.rs) returns `editor_metrics` for the matching instance and generation. The [desktop cache](../../ui/src/plugins/hosts.rs) checks the revision and generation before updating a row.

On each open, the [floating frame](../../ui/src/wrapper/frame.rs) converts the client from pixels to points once and adds frame margins, the title and the measured controls. It measures again after toolbar wrapping, native size changes or a DPI change. Manual sizing remains possible and shared dock extents stay intact. When space is short the [viewport](../../ui/src/wrapper/native.rs) reserves space for scrollbars. The original [placement calculation](../../engine/src/plugins/host/worker/surface.rs) shifted the full popup and clipped both paint and hit testing to the visible area. In `8b848e83`, the desktop switched to [drawing the editor as a texture](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.md).

## Checks and limits

- [Frame simulations](../../ui/src/wrapper/frame/tests.rs) cover reopening, DPI, toolbar wrapping, manual resizing and a smaller workspace. [Viewport simulation](../../ui/src/wrapper/native.rs) checks both scroll offsets and scrollbar clearance.
- [Worker simulation](../../engine/src/plugins/host/worker/surface.rs) · `scrolling_moves_the_full_popup_and_clips_in_client_pixels` checked negative monitor coordinates and stale offsets after a client shrank. [IPC simulation](../../engine/src/plugins/host/ipc/tests.rs) checks that measurements require an approved open view.

Static inspection traced client dimensions from the worker to the floating frame. Targeted formatting and whitespace checks passed. The integrated frame, viewport, worker and IPC simulations passed. Real Windows sizing, pointer hit testing and changes between displays remain unverified.

## Changed requirement for the first layout

The desktop should acknowledge a local open immediately, even before a new device has an instance ID. Previously the viewport could register all available space before it had measurements. That provisional rectangle could reach the worker and then move when the real size arrived.

In `257c4007`, the [launch queue](../../ui/src/plugin_launch.rs) tracks a loading window by local ticket. A confirmed addition or replacement supplies the instance ID. The next snapshot must match the project and device, and editor status must match the host generation. Manual opens share the same path. Closing the loading window cancels the open without undoing the edit. After placement, retry starts by inspecting the host. Undo, replacement, a project switch or disconnection must not let a late reply open a different device.

Keep the window until the editor is open, placement is no longer pending and valid `editor_metrics` are available. Finish any drag or close gesture first. In `7b699fe0`, `Frames::open_from` uses the last rectangle to center the floating Wrapper. Measure the controls at the target width without registering a native surface. Constrain the result to the workspace and expand over about 200 ms. Skip interpolation when interface animations are off. A docked tab keeps the shared extent. Only the final layout can supply the visible placement.

Static review of the [launch tests](../../ui/src/plugin_launch/tests.rs) found `both_entry_points_wait_for_the_exact_measured_client_and_cancel_before_handoff` and `failed_or_expired_editor_retries_only_the_same_live_generation` in `tests/loading.rs`. The frame tests include `wrapper_sizing_expands_from_the_moved_placeholder_without_intermediate_slots` and cases for disabled animation, docking and invalid measurements. The integrated tests passed. They do not measure first paint with a live editor.

Related cases · [A native editor flashes in a separate window before embedding](cde6e24a-ae3b-45dc-980b-93a436c1100d-embedded-editor-first-show.md) · [Switching from Parameters to Native briefly leaves a blank Wrapper](2540b656-ff07-4994-827b-687a586b82b0-wrapper-body-switch.md) · [Native editors cannot follow independent Wrapper zoom](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.md) · [Floating panels keep their old title bar position after layout restore](1c961ee9-bd8e-4a4a-a839-9c27cafa9ad2-cached-title-position.md)

## Fractional DPI in a texture view

The [frame measurement](../../ui/src/wrapper/frame/sizing.rs) left a 1.5-pixel margin for rounding when computing the window size. Including that margin in the image stretched a one-to-one client and shifted input during scrolling. At 175% scaling, converting 57 pixels to points and back can also land just above 57. Rounding up again excluded another column.

Keep the margin in the outer window. Size the image from the actual client. [Placement](../../ui/src/wrapper/geometry.rs) and [pointer mapping](../../ui/src/wrapper/texture.rs) use the same pixel boundaries. The [fractional DPI tests](../../ui/src/wrapper/geometry/tests.rs) and [scrolling and resize tests](../../ui/src/wrapper/texture/tests.rs) passed with simulated input. Mixed-monitor rendering remains unverified.
