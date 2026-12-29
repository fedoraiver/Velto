# 028 · An instrument added in Inspector cannot start behind effects

English | [中文](028-inspector-instrument-position.zh.md)

## Symptoms and reproduction

Place an effect first and then add an instrument through Inspector. A successful text edit alone did not mean the host would accept an instrument in a later slot.

## Cause and fix

Inspector used the append default, unlike the other entry points. Route catalog choices through the same placement checks. Insert an instrument first on an eligible source track, append effects, ask about an unknown role and constrain replacement to the selected instance. Preserve manual offline placeholders.

## Checks and limits

`inspector_catalog_uses_slot_rules_and_reviews_unknown_roles_and_replacements` verifies the plan. Check the resulting add response through the launch queue as a second boundary. No native instance was started.

Source · [placement.rs](../../ui/src/plugins/placement.rs) · `c0bc86f`

Related cases · [029](029-effect-group-shift.md) · [031](031-editor-label-double-click.md)
