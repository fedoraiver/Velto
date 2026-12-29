# Cleared shortcuts come back after restart

English | [中文](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.zh.md)

## Symptoms and reproduction

A user can remove an action yet still see a factory hint or trigger. Test both the empty list and a settings file without the field.

## Cause and fix

A fallback can recreate factory entries or bypass binding lookup. Read factory definitions when resolving inherited presets and apply saved overrides and removals, including an explicitly empty list. Initialize bindings from the defaults only when the setting is missing or the user requests a reset. Dispatch, menu hints and framework shortcuts must respect the same effective rows.

## Checks and limits

The empty, disabled, reordered and missing cases pass in `empty_disabled_reordered_and_missing_are_distinct`. Also check the actual action and its displayed hint after reload. A JSON round trip alone cannot catch a framework fallback.

Source · [keyboard.json](../../assets/keyboard.json) · `fc18959`

Related cases · [Switching presets loses a layer or retains the old command](d0be486e-cdd5-4d39-849c-9972fb9989e4-masked-performance-layer.md) · [An unchanged mouse row causes an MCP permission denial](41b642f5-58d9-44ac-98bc-bf4fea0075ca-legacy-mouse-permission-diff.md) · [A roll click acts on the wrong note or editor](fc6c38a2-de85-4b02-b158-8989434a8a2d-roll-delete-target.md)
