# A roll click acts on the wrong note or editor

English | [中文](fc6c38a2-de85-4b02-b158-8989434a8a2d-roll-delete-target.zh.md)

## Symptoms and reproduction

The FL Studio workflow added a mouse requirement to the keyboard presets. Reproduce with one note selected and a different occurrence under the pointer. Also try a right click on empty space.

## Cause and fix

A global erase preference cannot express roll-only behavior. Resolve the effective gesture against editor, window, object and tool. Let the hit occurrence supply the edit ID. A drag or a click on a different object must not complete a double-click.

## Checks and limits

The shipped preset tests passed on docked and detached rolls. `tools/input_presets_tests.py` checked the edit and one undo against a temporary project. Arrangement targeting, menus and explicit clears are separate checks. No note playback was involved.

Source · [mouse_bindings.rs](../../ui/src/arrangement/tests/mouse_bindings.rs) · `4511174` · `9c528d2`

Related cases · [Cleared shortcuts come back after restart](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.md) · [Dragging a folded chord changes its visible spacing](d69612d2-9d0f-4fa9-918f-d666c08ac9f7-folded-chord-drag.md)

## Explicit groups and empty clicks

Select all previously built an implicit selection, so moving the pointer could hide the highlights. The FL Studio empty-space binding could also create a note while a group was selected. [The piano roll](../../ui/src/arrangement/piano.rs) now retains an explicit selection for select all and exposes Deselect notes in its menu. With the selection tool, one empty click clears an explicit group without creating a note or moving the playhead. The next independent click uses the configured gesture. Hover remains an implicit target.

[Hover tests](../../ui/src/arrangement/tests/piano_hover.rs) and [simulated clicks](../../ui/src/arrangement/tests/mouse_bindings.rs) passed, including menu selection and deselection in docked and detached views. Native pointer input was not tested.
