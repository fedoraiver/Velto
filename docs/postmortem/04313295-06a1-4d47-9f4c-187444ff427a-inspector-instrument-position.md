# An instrument added in Inspector cannot start behind effects

English | [中文](04313295-06a1-4d47-9f4c-187444ff427a-inspector-instrument-position.zh.md)

## Symptoms and reproduction

Place an effect first and then add an instrument through Inspector. The text edit could succeed even though the host rejected an instrument in a later slot.

## Cause and fix

Inspector used the append default, unlike the other entry points. Route catalog choices through the same placement checks. Insert an instrument first on an eligible source track, append effects, ask about an unknown role and constrain replacement to the selected instance. Preserve manual offline placeholders.

## Checks and limits

`inspector_catalog_uses_slot_rules_and_reviews_unknown_roles_and_replacements` verifies the plan. Also check how the launch queue handles the add response. The test started no native instance.

Source · [placement.rs](../../ui/src/plugins/placement.rs) · `c0bc86f`

Related cases · [Inserting the first instrument retires running effects](e88da53d-e49d-468f-b0ba-9fbc063484aa-effect-group-shift.md) · [Double-clicking a device label fails to open its editor](9773a49b-f7ac-48ab-a5a4-5c498ab2f0b3-editor-label-double-click.md)
