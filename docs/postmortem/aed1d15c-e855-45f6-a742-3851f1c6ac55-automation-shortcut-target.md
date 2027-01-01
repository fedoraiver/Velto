# Keep automation shortcuts on the edited track after synchronization

English | [中文](aed1d15c-e855-45f6-a742-3851f1c6ac55-automation-shortcut-target.zh.md)

## Trigger and cause

Move a pan point under the second track in Arrangement. After the new document arrives, invoke **Select all points** and **Delete points** without another click. In the failing simulation, the desktop requested a replacement of the first track's independent MIDI curve, leaving only its initial point. The test inspected the outgoing request in memory.

A gain or pan edit can update native track points in a `transaction`. The [temporary lane](../../ui/src/curves/tracks/target.rs) has no saved instance in that case. A revision change discarded it. The [editor](../../ui/src/curves/mod.rs) kept the embedded shortcut context but restored focus from the separate Curves panel's list. That list could start with an unrelated instance.

## Fix

Remember the binding that received the gesture. On a new revision, regenerate the native lane from current track points only if its target, mapping and interval still match. When an edit creates a saved instance, follow that binding. Drop the edit target if the instance disappears, changes its target or splits the draft interval. A pending result for another lane cannot take focus while editing in Arrangement. The full panel can choose its first lane again when the user returns to it.

## Verification

The [headless regression](../../ui/src/curves/tests/arrangement_automation.rs) failed before the fix and passed afterward on Windows. The same two bound actions now send one deletion for the original point on `track:other:pan`. Related checks cover the first saved instance, a shortened gap, removal, rebinding and returning to Curves. This is separate from [choosing the active tool on pointer press](e4bd60bc-5f54-41b4-9c90-0452445fee01-embedded-curve-tool.md). Physical keyboard input, native plug-ins and macOS remain unverified.
