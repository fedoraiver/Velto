# Floating panels keep their old title bar position after layout restore

English | [中文](1c961ee9-bd8e-4a4a-a839-9c27cafa9ad2-cached-title-position.zh.md)

## Symptoms and reproduction

Move and resize a floating panel, then restore its original layout while it is still open. The title bar could stay at the dragged position. Shrinking the workspace could also leave a panel outside the newly calculated bounds. Compare the rectangle egui actually draws with the target rectangle.

## Cause and fix

Both [studio panels](../../ui/src/detached.rs) and [floating Wrapper frames](../../ui/src/wrapper/frame.rs) already fitted the requested rectangle to the workspace. After `current_pos` set the origin, egui could reapply the cached pivot of a movable window. The size could be correct while the origin was stale.

In `47cd8a5`, both paths use `fixed_pos(rect.min)` and equal minimum and maximum sizes for the correction pass. They skip a second constraint using the old size. Apply the override only when previous geometry is missing or either corner differs by more than one physical pixel. Later passes can then accept drags and resizes without treating rounding differences as position changes.

## Checks and limits

- [Panel simulations](../../ui/src/detached/tests.rs) compare hide and show with explicit restoration in `title_drag_and_corner_resize_survive_hide_and_explicit_layout_restore`. `offscreen_panel_is_clamped_and_stays_inside_the_workspace` checks the bounds and pin state after a resize.
- [Wrapper simulations](../../ui/src/wrapper/frame/tests.rs) check the actual egui rectangle and stable content ID in `title_drag_corner_resize_and_live_layout_restore_preserve_the_body_id`. `restored_preferences_never_open_instances_or_lose_geometry_on_small_screens` checks recovery after the workspace grows again.

Static inspection confirmed the override in both paths. The simulations were not run for this record. Windows display changes and mixed-DPI dragging remain unverified.

Related case · [A restored window has no reachable title bar](dfde5d57-9bdc-4450-9a42-403000873c88-unreachable-title-bar.md)
