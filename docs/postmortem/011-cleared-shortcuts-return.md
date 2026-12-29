# 011 · Cleared shortcuts come back after restart

English | [中文](011-cleared-shortcuts-return.zh.md)

## Symptoms and reproduction

A user can remove an action yet still see a factory hint or trigger. Test both the empty list and a settings file without the field.

## Cause and fix

A fallback can recreate factory entries or bypass binding lookup. Read factory definitions when resolving inherited presets and apply saved overrides and removals, including an explicitly empty list. Initialize bindings from the defaults only when the setting is missing or the user requests a reset. Dispatch, menu hints and framework shortcuts must respect the same effective rows.

## Checks and limits

The empty, disabled, reordered and missing cases pass in `empty_disabled_reordered_and_missing_are_distinct`. Also check the actual action and its displayed hint after reload. A JSON round trip alone cannot catch a framework fallback.

Source · [keyboard.json](../../assets/keyboard.json) · `fc18959`

Related cases · [012](012-masked-performance-layer.md) · [013](013-legacy-mouse-permission-diff.md) · [014](014-roll-delete-target.md)
