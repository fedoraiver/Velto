# Mutually exclusive shortcuts appear as conflicts

English | [中文](64acf22d-918d-48f7-b10f-a684f77e1e97-disjoint-keymap-conditions.zh.md)

## Symptoms and reproduction

Preview the [FL Studio keyboard preset](../../assets/keymaps/fl_studio.json) without local edits. The preview reported five pairs that could never compete. Ctrl+M switches behavior with piano roll focus. Delete accounts for three pairs because it has separate commands for the piano roll, Arrangement and curves. Ctrl+A has separate commands for the piano roll and curves.

## Cause and fix

The [preview](../../protocol/src/keyboard/presets.rs) assigned a reason to matching keys or chord prefixes without checking whether both conditions could hold. The [desktop](../../ui/src/actions.rs) derives `pianoRollFocus` and `arrangementFocus` from one `panel` value. Selections can coexist across panels.

Use the [dispatch parser](../../protocol/src/conditions.rs) to read typed comparisons and boolean operators. The [overlap check](../../protocol/src/conditions/overlap.rs) treats those two focus flags as panel comparisons and skips a pair only when every combination of branches is contradictory. A parse error or an expansion beyond 32 branches or 32 requirements per branch leaves the warning visible. Preview analysis never changes the effective bindings.

## Verification and limits

An isolated model checked 640 contexts per pair. All five warnings disappeared and each binding remained reachable. Comparing 32,640 generated pairs with truth tables found no suppressed overlap. The [preset tests](../../protocol/src/keyboard/presets/tests.rs) cover focus, rebinding, clearing, chord prefixes and conflict reasons. The [condition tests](../../protocol/src/conditions/overlap.rs) cover negation, comparisons and analysis limits. The integrated Rust tests passed for the shared detector, the public keymap preview and focus-based keyboard dispatch. Native desktop input was not exercised.

Related cases · [Switching presets loses a layer or retains the old command](d0be486e-cdd5-4d39-849c-9972fb9989e4-masked-performance-layer.md) · [Cleared shortcuts come back after restart](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.md)
