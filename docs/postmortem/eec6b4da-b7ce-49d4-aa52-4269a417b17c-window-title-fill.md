# Plug-in windows had a gray title bar beside the blue Settings title

English | [中文](eec6b4da-b7ce-49d4-aa52-4269a417b17c-window-title-fill.zh.md)

## Requirement and cause

The title bar above **Analog Lab V · Track 7** should match Settings, even when another window has focus. The plug-in draws the editor below that bar. Velto draws the bar itself.

egui uses the theme's open-widget fill for the active title. Inactive windows used the frame background. The [wrapper](../../ui/src/wrapper/frame/chrome.rs) and [loading window](../../ui/src/wrapper/loading.rs) used a faint background, and [confirmation dialogs](../../ui/src/widgets/modal.rs) drew the title directly on the dialog.

## Fix

[Standard windows](../../ui/src/detached/window.rs) now set the title frame's fill explicitly. The [shared painter](../../ui/src/widgets.rs) uses the same `widgets.open.weak_bg_fill` for custom titles, including the transition from the loading window to the editor. The [theme](../../ui/src/theme/style.rs) supplies the blue in the default palette. Changing the palette still changes the title. Only a fully folded window rounds the bottom of the title bar.

The [UVR6 stem separation window](../../ui/src/media/separation.rs) disabled folding and bypassed the inactive title fill. It now uses the shared title bar with its original ID and request handling. Check every window constructor when auditing coverage. The [separation test](../../ui/src/media/separation/tests.rs) keeps a second window in front and checks for unintended requests while folding, restoring and closing the form.

## Verification

The [theme tests](../../ui/src/theme/hover_tests.rs) check two windows at once. The [recovery](../../ui/src/draft_recovery/tests.rs) and [wrapper](../../ui/src/wrapper/frame/tests/fold.rs) tests inspect the painted fill after folding. These checks use egui shapes and simulated input. They do not sample a physical display or run a third-party editor.

Related issue · [A folded plug-in window kept its full width](1e6cc819-1071-404e-b71d-a2d2d06acc83-folded-wrapper-width.md)
