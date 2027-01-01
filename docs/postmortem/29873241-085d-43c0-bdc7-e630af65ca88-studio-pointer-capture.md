# Keep editor input when Studio owns the source capture

English | [中文](29873241-085d-43c0-bdc7-e630af65ca88-studio-pointer-capture.zh.md)

## Failure and cause

The embedded editor appeared unresponsive. The recording did not identify where a press was lost. In a synthetic dispatch sequence the foreground Studio window owned capture before the worker drained the press. [Input policy](../../engine/src/plugins/host/worker/input_policy.rs) treated it as an unrelated window and cleared the queue. This sequence explains one way to lose input. It may not explain every vendor symptom.

## Boundaries

[The relay](../../engine/src/plugins/host/worker/relay.rs) distinguishes the verified source owner from a plug-in target. It never sends input to that owner or releases its capture. Focus, process, instance, size and child checks still apply. Once a plug-in child captures the pointer, losing capture cancels the gesture. [Texture input](../../ui/src/wrapper/texture.rs) cancels active gestures while resizing and waits for the current stream to be presented. See [occlusion and capture](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.md).

## Verification

`texture_relay_studio_capture_keeps_the_gesture_on_the_pressed_child` failed with the old policy in an isolated fixture. All 15 fixture cases passed after the change. `texture_floating_controls_change_the_next_frame_at_open_zoom_and_tab_return` checks a simulated button, knob, wheel, release, loss of focus and next-frame pixels at fractional DPI. All 13 relay tests and 13 texture tests passed in the integrated build. Physical capture, native child controls, IME and the user's plug-in were not exercised.
