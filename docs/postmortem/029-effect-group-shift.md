# 029 · Inserting the first instrument retires running effects

English | [中文](029-effect-group-shift.zh.md)

## Symptoms and reproduction

Prepend an instrument before a running effect chain. All effect indices shift by one. Starting only the new instrument then leaves the previous effects inactive.

## Cause and fix

Strict positional matching mistook a uniform offset for replacement. During reconciliation only, recheck the original track, consecutive slots, module path, class, fingerprint, state and order of the entire ready effect group before updating positions. Reapply bus and plan checks. Leave other identity checks strict.

## Checks and limits

The three `shifted_effects_` metadata cases cover insert and undo, partial changes and rewired buses. Reject incompatible groups without partially moving them. Actual processor continuity was not measured.

Source · [mod.rs](../../engine/src/plugins/host/mod.rs) · `19d1817`

Related cases · [026](026-duplicate-instrument-return.md) · [028](028-inspector-instrument-position.md) · [034](034-second-placement-cancels-first.md)
