# The maximize button highlights but ignores the click

English | [中文](024dfce7-06aa-4e35-ad1e-f6b354428c53-maximize-button-input.zh.md)

## Symptoms and reproduction

Open Settings and hover over the main window's maximize button. Windows 11 may offer Snap Layouts while the button looks active. A click may leave the window unchanged. Settings is an egui window inside the main viewport.

## Cause and fix

The previous design requested native Snap on hover. The new requirement is highlight only. The click defect arose because returning `HTMAXBUTTON` for a drawn control sent pointer input to the non-client area while egui waited for a client press and release. A separate hover check could paint the highlight without delivering a click.

Keep the button in `HTCLIENT`. Use one egui response for feedback and the maximize or restore command. Reserve native hit testing for resize edges. If the resize hook fails after hiding the frame, start resize drags from client edges. If the app cannot verify removal of the system frame, leave the system in charge of the caption and omit duplicate controls.

## Verification and limits

Use `settings_stays_open_while_maximize_highlights_and_toggles_once_on_release` and `native_frame_keeps_settings_and_title_without_duplicate_caption_controls` in [title bar tests](../../ui/src/titlebar/tests.rs). Check both frame fallbacks and DPI changes in [window frame tests](../../ui/src/window_frame/tests.rs). The focused title bar and frame simulations passed. They cannot establish which frame was active on the reported machine. An actual system caption can still show Snap. Verify Windows 11, mixed-DPI monitors and the physical click separately.

Source · [Title bar](../../ui/src/titlebar.rs) · [Windows hit testing](../../ui/src/window_frame/windows.rs)
