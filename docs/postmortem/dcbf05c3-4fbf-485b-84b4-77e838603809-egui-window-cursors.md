# Numeric fields and floating windows lose the themed gesture cursor

English | [中文](dcbf05c3-4fbf-485b-84b4-77e838603809-egui-window-cursors.zh.md)

## Symptoms and cause

Hover over a draggable number at either limit, a docked Wrapper boundary or a floating window edge or corner. egui requests a platform resize icon for these controls. The cursor resolver preserved every such request, including those from Velto's own widgets. Moving a floating window could also leave the selection arrow visible because egui moves the window without requesting a move icon.

## Fix

In [cursor.rs](../../ui/src/cursor.rs), require a hovered or captured egui drag target before theming resize icons. Use stretch for width and velocity for height. For corners, [rotate the stretch strokes and hotspot](../../ui/src/cursor/glyph.rs) together by 45 degrees in the appropriate direction and cache each orientation separately. Preserve the original system icon when themed cursors are off.

Use the move shape while dragging an egui title. Recheck the `__title_click` response ID when upgrading egui. The [Wrapper frame](../../ui/src/wrapper/frame.rs) uses a titleless window, so its area response identifies the move. The body has a separate drag target.

## Checks and limits

Static inspection against egui 0.36.2 confirmed the icon and capture paths. Targeted formatting and whitespace checks passed. The following in-memory checks were added but have not run here. Native frame behavior, vendor editors and platform cursor composition remain unverified.

- [Cursor tests](../../ui/src/cursor/tests.rs) cover `drag_value_uses_stretch_at_limits_and_during_capture`, `floating_window_title_and_edges_use_distinct_theme_shapes` and `diagonal_stretch_rotates_custom_lines_and_hotspots_before_caching`.
- [Wrapper tests](../../ui/src/wrapper/frame/tests.rs) cover `wrapper_move_corners_and_docks_use_themed_cursors`.

Related cases include [mixer faders and dividers](f6e1a262-a237-4a9d-9186-67227208bd21-native-resize-cursor.md) and [routing drag targets](7f8d3588-854a-4ab9-ad1b-06c96174eae7-routing-drag-cursors.md).
