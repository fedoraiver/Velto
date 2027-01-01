# Docking a panel across the whole workspace

English | [中文](7bf06ad2-acaf-440c-9f2d-1fd8ff64f3dd-docking-edge-targets.zh.md)

## Symptoms and cause

With two groups side by side, drag a tab to the top of one group to make a row above both. The old drop handler could insert the tab or split that group. Moving farther up onto the main window's top bar left no target. The handler searched only group rectangles and anchored each move to a panel in the group. A full-width row requires a split at the root of the [workspace tree](../../ui/src/layout.rs).

**Revised requirement.** Preview the layout only while dragging. Earlier versions also previewed menu items on hover, moving panels while the user was choosing a command. During a drag, testing against the rectangles just drawn can make a tab slide away from a stationary pointer and change the insertion slot again.

## Keep the target stable

1. In [`hit`](../../ui/src/layout/preview.rs), check the entire top and bottom bars first, including the corners. Then check the side strips, which widen at the arrows. These targets use `Op::Move` with no anchor. Only then look for a tab slot, merge or split within a group. A small margin keeps a slight reversal near a bar or tab midpoint from immediately switching targets.
2. Capture the source workspace and its drop zones when preview starts. Resolve the pointer against those zones on every pass. Build each new candidate from a copy of the source and reuse it while the target stays the same and the candidate remains unchanged. Count [tab slots after removing the dragged tab](09150808-cbe5-489b-9336-c74efafe7155-tab-insertion-index.md). Use the currently visible rectangles to start the next animation. Identify tabs by panel ID so a new split cannot change the dragged tab's identity.
3. In the [main window](../../ui/src/main.rs), disable panel input during preview and isolate changes to desktop preferences in a temporary copy. Keep a floating panel open while previewing its return. Draw a translucent blue fill and outline over the moving panel's current bounds, including during animation. The overlay has no hit area. Release on a valid target to apply the move once, or cancel to discard the preview.
4. In `tab_menu`, leave the layout unchanged on hover and pointer press. Apply the selected docking command once on click. Dismissing the menu leaves the panel in place.

## Checks and limits

Source review confirmed that `Interaction::target` reads the captured zones while `Motion::new` receives the latest visible zones. The [geometry tests](../../ui/src/layout/preview.rs) check bar priority, small reversals and animation changes. The [simulated input tests](../../ui/src/layout/preview_tests.rs) compare the preview with the committed layout, count operations and check that Esc or focus loss prevents a later release from committing. They also cover redocking a floating panel within the main viewport.

The earlier integration run passed all 10 tests then in `layout::preview_tests`. `drop_highlight_tracks_the_animated_split_and_clears_outside` checks the highlight during animation and after the pointer leaves the viewport. `window_docking_menu_keeps_the_layout_until_each_side_is_clicked` checks all four directions. Dragging and animation on a physical display remain unverified.

## Reusing work during a drag

The dock rebuilt its lists of zones and tabs on every pass. During a drag it also copied the workspace and applied the same move repeatedly, even when only the animation had advanced.

[Dock layout](../../ui/src/layout.rs) now reuses the buffers in draw order, overwrites the live rectangles and drops unused zones. The [preview](../../ui/src/layout/preview.rs) still tests the pointer and advances motion on every pass. A different target, including leaving all targets, discards the candidate. A tab click or divider drag that changes the temporary tree prevents reuse on the next pass. A change to the work area, root or maximized panel clears the preview, as does hiding the dragged panel. On tab release, resolve the drop again at the release position.

Three [headless tests](../../ui/src/layout/preview_tests.rs) passed in both serial and four-thread runs.

- `dock_reuses_tab_storage_but_refreshes_hit_rectangles` found the same zone and tab buffer addresses across eight unchanged frames. Changing the padding and work area updated the rectangles. Maximizing one group left one zone.
- `dock_preview_builds_once_per_target_while_motion_advances` counted one candidate through the animation, a second at the bottom edge and a third outside the viewport. Releasing at the top committed one move there.
- `dock_preview_discards_pass_local_tab_clicks_and_resized_sources` verified that a temporary tab selection did not persist and resizing cleared the preview.

These checks leave total allocations, frame times and native multi-display dragging unmeasured. For another source of repeated layout work, see [Measuring hidden menus in the compact title bar](2f5146f1-5394-4992-b23b-bea1fa78a78c-compact-menu-measurement.md).
