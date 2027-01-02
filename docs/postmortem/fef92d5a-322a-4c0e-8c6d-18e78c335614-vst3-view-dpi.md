# Align high-DPI VST3 controls with their visible positions

English | [中文](fef92d5a-322a-4c0e-8c6d-18e78c335614-vst3-view-dpi.zh.md)

## Trigger and evidence

On Windows at 144 DPI, Analog Lab V VST3 opened and the pointer reached the [visible JUCE child](4529212c-1a57-4d32-8301-8ab311257b1e-juce-window-hit.md). Dragging the visible Brightness knob did nothing in both Native and External. The problem reproduced on a fresh instance before any save. In a 1280 × 886 client, the visible center at (147, 580) had no hover feedback. At (98, 682) the value appeared and dragging changed it from 0.223 to 0.391. The offset matched a 1.5× scale around the lower left of the client.

## Cause and fix

Both frame and child reported 144 DPI. The view returned `kNoInterface` for [VST3 content scaling](https://github.com/steinbergmedia/vst3_pluginterfaces/blob/4f547e8e102b47de4a8b8aaf343c73b700786372/gui/iplugviewcontentscalesupport.h). Hosting it in a per-monitor-aware window left its drawing and hit testing in different units. The experiment kept view creation unchanged and scoped [Windows DPI virtualization](https://learn.microsoft.com/en-us/windows/win32/hidpi/high-dpi-improvements-for-desktop-applications) to attachment. Frame and child then reported 96 DPI and the worker measured 1920 × 1329 physical pixels after restoring its context.

In `e3d61cd7`, [attachment](../../engine/src/plugins/host/native/attachment.cpp) checks the actual hidden frame above 96 DPI. Only an explicit missing interface with a null result selects Windows scaling. The host destroys the provisional frame before creating its replacement and before offering the frame to the view. Scoped restoration covers failure, synchronous resizing and teardown. Scale refusals and query errors keep the existing [zoom negotiation](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.md). The host leaves user zoom, process DPI and system settings alone.

## Verification and limits

The Windows run passed five native build and regression checks. The in-memory [editor tests](../../engine/src/plugins/host/native/editor_test.cpp) exercise 96 and 144 DPI, interface errors, post-attachment scale retry, replacement and attachment failure, and caller context restoration. With the production bridge, a physical drag at the visible center changed Brightness from 0.223 to 0.439 in Native and then to 0.655 in External. Returning to Native and reopening retained the same host and control position.

A virtualized `PrintWindow` image showed black padding. Verify the visible screen and point ownership separately. Follow up on [physical clipping and texture input](cb87cd96-1b94-4547-be9d-c42a3619b36a-virtualized-editor-region.md). Mixed-DPI monitor changes, other views that scale themselves without this interface, and bitmap sharpness remain unverified.

### Limitation found in an independent retest

On Windows, `81d200e3` used a production bridge built from the same source as `24adf2bf`. In a fresh isolated project, Analog Lab V VST3 loaded on Track 8. MCP reported `editor_open=true` and `WindowFromPoint` hit JUCE. Before the first scroll, sampling 1800 × 1050 desktop pixels with `GetDC(NULL)` and `BitBlt` showed only Studio's background, even with `CAPTUREBLT`. The older bridge used for the successful drag also produced a blank capture. A fresh instance opened directly in External yielded a solid white capture. Three independent workers ran the test bridge with PMv2 at 144 DPI throughout, with a switch to 96 DPI after `createView`, or with 96 DPI from the start of `createView`. Both visible JUCE layers had the expected sizes in each run, and all three External captures were white.

**A blank capture cannot establish that the physical monitor was blank.** With production DLL `24adf2bf` and Rust build `d6cdabb0`, two independent MCP runs reported `editor_open=true` for VST2 and VST3. Desktop GDI samples of both External client areas were white, as was the central 650 × 400 area of the VST3 window captured with Windows Graphics Capture (WGC). A standalone Win32 OpenGL control window changed color every frame in the foreground without loading Velto or any plug-in. After a buffer swap, `GL_FRONT` returned RGBA (158, 0, 191, 255) without GL errors, while desktop `GetPixel` and WGC targeting the window by HWND both returned white. Changing only the fill to GDI gave the expected RGB (127, 0, 191) through both methods. No system settings changed. The plug-in's appearance on the physical monitor still needs independent verification. The evidence cannot confirm a fix or attribute the blank captures to DPI, the parameter queue, the vendor or the driver.
