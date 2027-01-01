# Opening Settings search could change preferences

English | [中文](ca45fd8a-7a25-49ae-9d1c-929a7c42fa46-settings-search-side-effects.zh.md)

## Trigger and cause

Open Settings search with Extensions as the last page and a registered action without a saved placement. Before the first character arrived, the empty query allowed the old page to draw. The [extension editor](../../ui/src/extensions.rs) creates a default placement when it draws an expanded action. Focusing search alone could therefore change desktop settings. A printable shortcut could also send its own character into the new field.

## Fix

[Navigation](../../ui/src/preferences/navigation.rs) shows a search prompt while the empty field requests or holds focus and no filter is active. It requests focus after processing the opening event. During text composition, the [floating window handler](../../ui/src/floating.rs) leaves cancellation to the input method. Clearing filters keeps Settings on the activation stack, including when egui repeats a layout pass.

## Verification and limits

The [navigation tests](../../ui/src/preferences/navigation/tests.rs) used a registered action, a pending backup edit, paste and simulated composition. The desktop stayed unchanged, the draft survived and no action ran. Opening audio, plug-in and gesture results issued no device or scan request. The [floating window tests](../../ui/src/floating/tests.rs) covered a printable binding, a popup and repeated layout passes. These checks passed on Windows x64 with headless egui. Native input methods and macOS remain unverified.

See also [shortcut lookup](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.md) and [returning to search results](fb66c53e-6751-40ce-98d9-cfd7041743b3-settings-frame-jumps.md).
