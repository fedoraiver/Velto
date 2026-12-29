# A restored window has no reachable title bar

English | [中文](dfde5d57-9bdc-4450-9a42-403000873c88-unreachable-title-bar.zh.md)

## Symptoms and reproduction

A removed display or a gap between monitors can leave the title bar outside every work area. Negative coordinates alone are valid on a secondary monitor.

## Cause and fix

Check whether enough of the title bar is usable on any monitor when creating or restoring a window. Move an unreachable frame to the nearest work area. Preserve client size, pin state and normal system dragging.

## Checks and limits

The isolated Windows probe recovered an offscreen test window at 150% DPI without activation or changing its size and pin state. Simulated cases cover gaps and negative coordinates. Physical hot unplug and mixed-DPI dragging remain unverified.

The original Windows fix was in `ui/src/detached/placement.rs` at `842bed0` and `8d6936d`. Since `03a7211`, [placement in detached.rs](../../ui/src/detached.rs) keeps floating panels inside the workspace.

Related cases · [Dragging a detached panel sends moves back to Windows](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.md)
