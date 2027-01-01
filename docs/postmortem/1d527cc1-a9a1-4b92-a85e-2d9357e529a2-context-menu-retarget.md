# Keep a context menu open when the target changes

English | [中文](1d527cc1-a9a1-4b92-a85e-2d9357e529a2-context-menu-retarget.zh.md)

## Symptom and cause

With the **Add clip** menu still open on an empty lane, right-click bar 12 on the Arrangement ruler. The ruler menu appeared for one frame and vanished. The grid and ruler share a response ID. In egui 0.36.2, the popup was open on the previous frame, so its default `CloseOnClick` policy could dismiss it with the same click that moved it. The piano roll reused its popup in the same way. Docked tabs had a second problem. Searching in tree order could find the old menu owner before the tab that received the click.

## Fix

[Timeline input](../../ui/src/arrangement/timeline.rs) checks the press, cancellation and project revision. [Arrangement](../../ui/src/arrangement.rs) and the [piano roll](../../ui/src/arrangement/piano.rs) resolve mouse bindings before showing a menu. The [shared popup helper](../../ui/src/widgets.rs) uses `IgnoreClicks` only on the frame that accepts a secondary click. On the next frame normal dismissal resumes. The [tab menu](../../ui/src/layout/preview.rs) gives the newly clicked tab priority over the previous owner.

## Verification

All nine `popup_retarget` tests and 57 related checks passed with simulated input in headless egui on Windows. The [canvas tests](../../ui/src/arrangement/tests/mouse_bindings/popup_retarget.rs) check the release and the following frame, switch in both directions and verify that only the final target receives one command. They also cover repeated clicks, menu occlusion, bindings, Escape, outside clicks and stale revisions. The [tab tests](../../ui/src/layout/preview_tests.rs) switch in both tree directions, maximize the last tab once and cancel on focus loss. Physical pointer input and macOS remain unverified.
