# Cleared shortcuts come back after restart

English | [中文](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.zh.md)

## Symptoms and reproduction

A user can remove an action yet still see a factory hint or trigger. Test both the empty list and a settings file without the field.

## Cause and fix

A fallback can recreate factory entries or bypass binding lookup. Read factory definitions when resolving inherited presets and apply saved overrides and removals, including an explicitly empty list. Initialize bindings from the defaults only when the setting is missing or the user requests a reset. Dispatch, menu hints and framework shortcuts must respect the same effective rows.

## Requirement change for closing floating windows

Esc now closes one window in reverse activation order by default. The user can rebind or remove `velto.close_last_floating_window` in any of the nine presets. A dialog that handles Esc directly would undo that choice. Filtering commands before resolving a key conflict could also let a lower-priority binding run during a drag. The [shortcut resolver](../../ui/src/actions.rs) picks the winning binding first, then checks whether the current interaction permits it.

The [desktop](../../ui/src/floating.rs) records the target when the action fires and checks it again after drawing. After you activate A, B, C and then A again, three presses close A, C and B in that order. A blocked or disappearing target consumes the request. Clearing a Settings search keeps that window active even if egui repeats the layout pass. A [detached panel returns to its group](eaf227d8-4c52-44b0-8638-5fbab15fe91d-detached-tab-position.md).

On Windows x64 at `b18e3b20`, 2 [preset tests](../../protocol/src/keyboard/presets/tests.rs), 28 headless UI tests and 17 keyboard resource checks passed. The [floating window tests](../../ui/src/floating/tests.rs) cover focus order, input ownership, draft protection and search. The [binding tests](../../ui/src/keyboard/tests/customization.rs) check hints and dispatch after reloading a changed or empty keymap. The [plug-in tests](../../ui/src/wrapper/tests.rs) used simulated views. Native focus changes and live vendor windows remain unverified.

## Finding a shortcut in Settings

**Requirement change.** Search must show the commands that can use a shortcut in each context. Keeping a single command per key loses valid bindings in other panels. Listing every saved row exposes disabled, shadowed or revoked shortcuts. Selecting a command by name alone could also open the wrong keyboard layer.

The [search catalog](../../ui/src/preferences/catalog/bindings.rs) groups bindings by layer and first stroke. It checks [conditions](../../protocol/src/conditions.rs) and extension permissions, then uses the shortcut resolver to identify the effective bindings. The [keyboard editor](../../ui/src/keyboard/editor.rs) uses the matching layer and waits for an existing edit to finish before switching. An unbound action remains searchable by name.

On Windows x64 the [catalog tests](../../ui/src/preferences/catalog/tests.rs) covered disjoint contexts, multi-step chords, explicit removals and revoked access. The [restart check](../../ui/src/keyboard/tests/customization.rs) passed with two snapshots from [temporary engine sessions](../../tools/e2e.py). A custom chord triggered Mixer under its saved condition. After an explicit clear and another restart, the chord had no effect and its hint stayed hidden. [Opening search](ca45fd8a-7a25-49ae-9d1c-929a7c42fa46-settings-search-side-effects.md) has separate checks for text input and focus.

## Checks and limits

The empty, disabled, reordered and missing cases pass in `empty_disabled_reordered_and_missing_are_distinct`. Also check the actual action and its displayed hint after reload. A JSON round trip alone cannot catch a framework fallback.

Source · [keyboard.json](../../assets/keyboard.json) · `fc18959`

Related cases · [Switching presets loses a layer or retains the old command](d0be486e-cdd5-4d39-849c-9972fb9989e4-masked-performance-layer.md) · [An unchanged mouse row causes an MCP permission denial](41b642f5-58d9-44ac-98bc-bf4fea0075ca-legacy-mouse-permission-diff.md) · [A roll click acts on the wrong note or editor](fc6c38a2-de85-4b02-b158-8989434a8a2d-roll-delete-target.md)
