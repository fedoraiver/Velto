# Keep editor input when Studio owns the source capture

English | [中文](29873241-085d-43c0-bdc7-e630af65ca88-studio-pointer-capture.zh.md)

## Failure and cause

The embedded editor appeared unresponsive. The recording did not identify where a press was lost. In a synthetic dispatch sequence the foreground Studio window owned capture before the worker drained the press. [Input policy](../../engine/src/plugins/host/worker/input_policy.rs) treated it as an unrelated window and cleared the queue. This sequence explains one way to lose input. It may not explain every vendor symptom.

## Boundaries

[The relay](../../engine/src/plugins/host/worker/relay.rs) distinguishes the verified source owner from a plug-in target. It never sends input to that owner or releases its capture. Focus, process, instance, size and child checks still apply. Once a plug-in child captures the pointer, losing capture cancels the gesture. [Texture input](../../ui/src/wrapper/texture.rs) cancels active gestures while resizing and waits for the current stream to be presented. See [occlusion and capture](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.md).

## Verification

`texture_relay_studio_capture_keeps_the_gesture_on_the_pressed_child` failed with the old policy in an isolated fixture. All 15 fixture cases passed after the change. `texture_floating_controls_change_the_next_frame_at_open_zoom_and_tab_return` checks a simulated button, knob, wheel, release, loss of focus and next-frame pixels at fractional DPI. All 13 relay tests and 13 texture tests passed in the integrated build. Physical capture, native child controls, IME and the user's plug-in were not exercised.

## A child takes capture after the press

In a Windows run at `a1cf89c4`, the Ample Guitar M VST3 editor displayed a CPU frame. PAN remained at 0 after a drag. The gear also failed to respond. All three recorded presses reached a child as `WM_LBUTTONDOWN`. No corresponding release entered the desktop mailbox. During a 900 ms hold, `GetGUIThreadInfo` on the Studio thread showed the worker child holding capture at 24 ms and no capture at 47 ms. Studio retained focus and foreground. The CPU sequence stayed at 1. The [shared texture publication failure](e6a25383-579b-4489-861f-ec8234019981-shared-texture-input.md) cannot explain this trace.

The [placement code](../../engine/src/plugins/host/worker/placement.rs) assigned Studio as the Win32 owner of the cloaked frame. [Cross-thread ownership joins input queues](https://devblogs.microsoft.com/oldnewthing/20130412-00/?p=4683). A child requesting capture during the synchronous press could take it from Studio. Accepting Studio capture before dispatch did nothing to protect it after the callback.

Keep the cloaked frame unowned and use a nonactivating tool window while embedded. Revalidate the original Studio handle, process, class, caption and foreground independently. Reject a new owner, lost cloak, stale stream or foreign child. Restore the original extended styles before applying the saved placement and revealing the external window. [Desktop disconnect](../../engine/src/plugins/host/placement.rs) requests restoration even for a hidden tab. [Rack shutdown](../../engine/src/plugins/host/worker/rack.rs) cancels input before the instances destroy their frames.

The [surface test](../../engine/src/plugins/host/worker/surface.rs) `editor_surface_capture_source_must_remain_unowned_and_out_of_the_shell` checks the extended styles and rejects ownership. The [relay test](../../engine/src/plugins/host/worker/input_policy/tests.rs) `texture_relay_child_capture_spans_pumps_only_while_queues_are_isolated` simulates a child capturing on press, dragging across pumps, releasing and cancelling on an ownership change. Static checks passed. These tests and the physical rerun are pending integration. Check capture on both threads, PAN readback, the next image, keyboard input, external activation, disconnect and shutdown. The observed screen cursor offset of (−199, 14) pixels still needs a separate check if a control reads global coordinates.
