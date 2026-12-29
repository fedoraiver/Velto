# Inserting the first instrument retires running effects

English | [中文](e88da53d-e49d-468f-b0ba-9fbc063484aa-effect-group-shift.zh.md)

## Symptoms and reproduction

Prepend an instrument before a running effect chain. All effect indices shift by one. Starting only the new instrument then leaves the previous effects inactive.

## Cause and fix

Strict positional matching mistook a uniform offset for replacement. During reconciliation only, recheck the original track, consecutive slots, module path, class, fingerprint, state and order of the entire ready effect group before updating positions. Reapply bus and plan checks. Leave other identity checks strict.

## Checks and limits

The three `shifted_effects_` metadata cases cover insert and undo, partial changes and rewired buses. Reject incompatible groups without partially moving them. Actual processor continuity was not measured.

Source · [mod.rs](../../engine/src/plugins/host/mod.rs) · `19d1817`

Related cases · [A shared instrument return duplicates an existing send](2ec4b68c-4e20-4172-ab11-9e31fc4d0b6e-duplicate-instrument-return.md) · [An instrument added in Inspector cannot start behind effects](04313295-06a1-4d47-9f4c-187444ff427a-inspector-instrument-position.md) · [Adding B cancels the pending editor for A](779f680f-605c-40d8-9bfa-1766abf6a37a-second-placement-cancels-first.md)
