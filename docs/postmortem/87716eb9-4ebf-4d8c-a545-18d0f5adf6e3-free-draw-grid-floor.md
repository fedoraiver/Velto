# Free drawing still enforces a grid-sized minimum

English | [中文](87716eb9-4ebf-4d8c-a545-18d0f5adf6e3-free-draw-grid-floor.zh.md)

## Symptoms and reproduction

A short drag remained at least a grid division long even with snapping bypassed. Compare the same endpoints at different zoom levels and grid sizes.

## Cause and fix

The display division had also become the minimum editable duration. Snap the two drag endpoints according to mode, preserve a separate click default and clamp only to valid positive time and project bounds.

## Checks and limits

`draw_uses_both_endpoints_and_clamps_only_to_available_time` exercises the lower bound. Relative mode keeps the original offset. Magnetic mode depends on screen distance. These checks cover time arithmetic without checking physical mouse precision.

Source · [time_snap.rs](../../protocol/src/time_snap.rs) · `e793f72`

Related cases · [Dragging a folded chord changes its visible spacing](d69612d2-9d0f-4fa9-918f-d666c08ac9f7-folded-chord-drag.md)
