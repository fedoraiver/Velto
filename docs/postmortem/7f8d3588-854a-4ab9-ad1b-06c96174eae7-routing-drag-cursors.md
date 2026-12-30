# Routing shows system cursors over valid and blocked inputs

English | [中文](7f8d3588-854a-4ab9-ad1b-06c96174eae7-routing-drag-cursors.zh.md)

## Symptoms and cause

Drag a routing cable from an output across an available input, a blocked input and empty space. [The cable preview](../../ui/src/patchbay/paint.rs) set platform copy and prohibited icons directly. [The cursor resolver](../../ui/src/cursor.rs) left them untouched even when Velto cursors were enabled.

## Fix and checks

Use the existing [validated drag](../../ui/src/patchbay.rs) to request copy, forbidden or move while the primary button is held. Give the request priority over canvas marks and retain the equivalent system fallback. Release ends the cursor request independently of any routing command.

Static inspection confirmed the capture and release paths. Targeted formatting and whitespace checks passed. The in-memory [routing test](../../ui/src/patchbay/tests.rs) `routing_drag_uses_themed_copy_forbidden_and_move_cursors` passed after integration. System cursor composition remains unverified.

See also [numeric fields and floating window gestures](dcbf05c3-4fbf-485b-84b4-77e838603809-egui-window-cursors.md).
