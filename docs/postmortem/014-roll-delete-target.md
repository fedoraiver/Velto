# 014 · A roll click acts on the wrong note or editor

English | [中文](014-roll-delete-target.zh.md)

## Symptoms and reproduction

The FL workflow added a mouse requirement to the keyboard presets. Reproduce with one note selected and a different occurrence under the pointer. Also try a right click on empty space.

## Cause and fix

A global erase preference cannot express roll-only behavior. Resolve the effective gesture against editor, window, object and tool. Let the hit occurrence supply the edit ID. A drag or a click on a different object must not complete a double-click.

## Checks and limits

The shipped preset tests passed on docked and detached rolls. `tools/input_presets_tests.py` checked the edit and one undo against a temporary project. Arrangement targeting, menus and explicit clears are separate checks. No note playback was involved.

Source · [mouse_bindings.rs](../../ui/src/arrangement/tests/mouse_bindings.rs) · `4511174` · `9c528d2`

Related cases · [011](011-cleared-shortcuts-return.md) · [016](016-folded-chord-drag.md)
