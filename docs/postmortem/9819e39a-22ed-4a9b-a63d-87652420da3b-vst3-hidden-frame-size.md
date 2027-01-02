# Windows clipped the hidden VST3 editor frame during attachment

English | [中文](9819e39a-22ed-4a9b-a63d-87652420da3b-vst3-hidden-frame-size.zh.md)

## Trigger and cause

After the [auxiliary input fix](93ddf5a2-8148-4d9b-8e02-16bf8978623f-vst3-auxiliary-only-inputs.md), Surge XT loaded on Windows. Opening its editor still returned `the worker could not size the hidden frame after attachment`. At 144 DPI the view requested a 3423 × 2133 pixel client. Including the borders and title bar, the [bridge](../../engine/src/plugins/host/native/editor.cpp) requested 3445 × 2189 pixels.

The trace showed a 3866 × 2186 tracking limit. [Windows checks the proposed window size](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-windowposchanging) during `SetWindowPos`. The call succeeded but the outer height stopped at 2186 pixels. The measured client was 3423 × 2130 both before and after attachment. The three missing pixels caused the exact size check to fail.

## Fit only the requested frame

During the bridge's resize call, the [frame](../../engine/src/plugins/host/native/frame_size.h) handles [WM_GETMINMAXINFO](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-getminmaxinfo) by raising each insufficient maximum tracking dimension to the requested outer extent. The override ends when the call returns. Minimum sizes, ordinary window resizing, hidden opening, the [1 to 16384 pixel limit per client axis](../../engine/src/plugins/host/native/attachment.cpp), frame ownership and exact client checks remain in force.

## Verification and limits

The Windows trace reproduced the same height limit on four attempts. The [hidden window regression](../../engine/src/plugins/host/native/editor_frame_test.cpp) sets that limit explicitly. It checks ordinary clipping, recovery of all three client pixels, a width over the limit and restoration of ordinary clipping. The [attachment tests](../../engine/src/plugins/host/native/editor_test.cpp) cover failure and cleanup with a simulated frame.

With the Windows x64 Release bridge at `6b370eee`, `velto_editor_frame_test`, `velto_editor_test` and `velto_vst3_bus_plan_test` all exited with code 0. The Surge XT VST3 editor opened. MCP reported the full 3423 × 2133 pixel client, `dpi=144` and `editor_open=true`. The host was still running normally 10 seconds later. This run did not verify longer sessions or other display scales. For sizing after attachment, see [A Wrapper opens at the wrong client size](849dd341-9616-4ee2-840d-37d14e6305a9-wrapper-client-size.md).
