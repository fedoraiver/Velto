# An unchanged mouse row causes an MCP permission denial

English | [中文](41b642f5-58d9-44ac-98bc-bf4fea0075ca-legacy-mouse-permission-diff.zh.md)

## Symptoms and reproduction

A client editing keyboard settings could be rejected when the saved desktop contained an older private mouse row with omitted fields.

## Cause and fix

Comparing a normalized new row with sparse stored JSON falsely classified migration as a new private binding. Normalize both sides before comparing. Preserve an unchanged row without granting the right to create or modify it.

## Checks and limits

`mcp_can_migrate_unchanged_private_mouse_rows_but_cannot_rebind_them` passed. Pair the permitted migration with a denied rebind and check the settings version and saved file after rejection. The project undo stack must remain independent.

Source · [tests.rs](../../engine/src/automation/keymaps/tests.rs) · `8c5e2c4`

Related cases · [Cleared shortcuts come back after restart](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.md)

## Follow-up after removal of gesture migration

`f8ec00e` removed the conversion of `gestures.double_click_draw` into mouse bindings. Without a saved list or selected mouse preset, the defaults apply. Keyboard edits preserve explicit rows, including an empty list. When a write first adds `keymaps`, [the permission check](../../engine/src/automation/keymaps.rs) still gives existing sparse rows the same IDs and defaults as the proposed rows before comparing them.

The [current tests](../../engine/src/automation/keymaps/tests.rs) separate these cases. `missing_explicit_and_empty_mouse_rows_survive_keyboard_writes_and_restart` checks the three list states across restart. `mcp_can_preserve_unchanged_private_mouse_rows_but_cannot_rebind_them` permits the keyboard edit and checks that a denied rebind leaves settings unchanged.
