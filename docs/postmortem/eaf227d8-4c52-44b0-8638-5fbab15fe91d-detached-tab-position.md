# Closing a floating panel moves its tab to the end

English | [中文](eaf227d8-4c52-44b0-8638-5fbab15fe91d-detached-tab-position.zh.md)

## Symptom and cause

In the default workspace, detach **Source** and close its window. Source returned after Curves, leaving its old slot between Steps and Actions empty. Moving Piano roll into a different group while Source was floating could also send Source to that group.

The [workspace](../../ui/src/layout.rs) saved the first other tab as `previous_tab`. That tab could be several positions away. On return, `Side::Center` appended the panel to whichever group contained that tab. The [close button test](../../ui/src/detached/tests.rs) checked focus and visibility, which both succeeded with the wrong order.

## Restore the group and position

The [return logic](../../ui/src/layout/return_tabs.rs) assigns a group ID on first detach and stores it with the adjacent panel IDs and zero-based index in the window's `origin`. Each layout validates group ID uniqueness and reserves IDs referenced by open or hidden windows. Deleting a custom panel clears its neighbor references in the active and named layouts.

1. Find the original group by ID. Reconstruct its tab order including floating siblings. Place adjacent floating tabs together after the surviving left neighbor, then try before the right neighbor. If neither remains in the group, clamp the saved index to the current length.
2. Count only docked tabs before the returning panel and insert it with `Side::Tab`. If the group disappeared, the first return creates a group on the panel's default side. Siblings can then rejoin it. Older layouts with only `previous_tab` retain the previous append behavior because the index was never saved.
3. Closing the [floating window](../../ui/src/detached.rs) or clicking **Dock** returns an open window. An explicit drop or menu destination takes precedence. Hiding a window preserves its placement. A late return cannot reopen a hidden or disabled panel.

## Verification and limits

Static inspection confirmed that closing the window reaches `Op::Return` and that the new test compares the resulting workspace with an explicit insertion at index 3. The [layout tests](../../ui/src/layout/return_tabs/tests.rs) cover every editor slot, moved neighbors, collapsed groups, all detach and return orders for three adjacent windows, and a custom panel in different saved layouts. The [custom panel test](../../ui/src/custom_panels/tests.rs) checks deletion with both visible and hidden windows.

Targeted formatting, whitespace and bilingual document checks passed. Compilation, the Rust tests, simulated egui input and interactive verification remain pending.

Related case · [Steps cannot be dropped before Mixer](09150808-cbe5-489b-9336-c74efafe7155-tab-insertion-index.md)
