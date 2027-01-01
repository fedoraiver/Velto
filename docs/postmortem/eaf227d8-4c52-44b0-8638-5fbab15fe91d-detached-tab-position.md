# A detached panel returns to the wrong tab position or split

English | [中文](eaf227d8-4c52-44b0-8638-5fbab15fe91d-detached-tab-position.zh.md)

## Symptom and cause

In the default workspace, detach **Source** and close its window. Source returned after Curves, leaving its old slot between Steps and Actions empty. Moving Piano roll into a different group while Source was floating could also send Source to that group.

The [workspace](../../ui/src/layout.rs) saved the first other tab as `previous_tab`. That tab could be several positions away. On return, `Side::Center` appended the panel to whichever group contained that tab. The [close button test](../../ui/src/detached/tests.rs) checked focus and visibility, which both succeeded with the wrong order.

Saving the group and tab position fixed that case but missed groups with a single tab. Put Inspector on the far left, Mixer to the left of Arrangement in the upper row and Curves across the row below. Detach Mixer, then close its window or click **Dock**. Mixer appeared below Curves. When the last tab left, `Node::remove` replaced the split with its surviving child. The group ID alone could no longer locate the divider, so Mixer took its default position at the bottom.

## Restore the group and position

The [return logic](../../ui/src/layout/return_tabs.rs) stores the group ID, adjacent panel IDs and zero-based index in the window's `origin`. Deleting a custom panel clears its neighbor references in the active and named layouts.

1. Find the original group by ID. Reconstruct its tab order including floating siblings. Place adjacent floating tabs together after the surviving left neighbor, then try before the right neighbor. If neither remains in the group, clamp the saved index to the current length.
2. If the group survives, count only docked tabs before the returning panel and insert it with `Side::Tab`. When detaching the last tab removes a divider, save its ID, ordered child IDs, orientation and ratio in the layout's `return_splits`.
3. On return, find the nearest saved divider with a surviving group or subtree on the other side. Rebuild that divider around the current subtree. This preserves later edits and lets groups return in any order. If no anchor remains, create the group on the panel's default side. The remaining tabs can rejoin it.

Closing the [floating window](../../ui/src/detached.rs) and clicking **Dock** both request `Op::Return`. An explicit drop or menu destination takes precedence. Removing an anchor discards the affected divider and preserves any usable outer links. Hiding a window preserves its placement. A late return cannot reopen a hidden or disabled panel.

[Layout loading](../../ui/src/preferences.rs) validates each workspace separately. Groups and dividers share an ID space that includes hidden windows and collapsed dividers. Validation rejects duplicate IDs, missing or cyclic links, two live sides of a supposedly collapsed divider and ratios outside 0.01–0.99. Layouts saved without `return_splits` can still load, but they lack the original geometry of a collapsed group.

## Verification and limits

For the earlier tab-order fix, the close button test compared the resulting workspace with an explicit insertion at index 3. The layout tests covered every editor slot, moved neighbors, collapsed groups, all detach and return orders for three adjacent windows, and a custom panel in different saved layouts. The Rust layout tests and simulated egui input passed. The [custom panel test](../../ui/src/custom_panels/tests.rs) checks deletion with both visible and hidden windows.

For the split fix, static inspection traced both controls to `Op::Return`. In the [layout tests](../../ui/src/layout/return_tabs/tests.rs), `closing_a_lone_mixer_restores_the_top_left_split_after_reload` compares every divider, ratio and tab after reloading the active and named layouts. Other cases cover edits while detached, hidden tabs, all 36 detach and return order combinations for three groups, explicit drops, lost anchors and invalid saved links. Targeted formatting, whitespace and bilingual document checks passed. On macOS all 15 layout cases and both headless window checks passed. Native window interaction remains unverified.

Related case · [Steps cannot be dropped before Mixer](09150808-cbe5-489b-9336-c74efafe7155-tab-insertion-index.md)
