# 006 · A restored window has no reachable title bar

English | [中文](006-unreachable-title-bar.zh.md)

## Symptoms and reproduction

A removed display or a gap between monitors can leave the title bar outside every work area. Negative coordinates alone are valid on a secondary monitor.

## Cause and fix

Check whether enough of the title bar is usable on any monitor when creating or restoring a window. Move an unreachable frame to the nearest work area. Preserve client size, pin state and normal system dragging.

## Checks and limits

The isolated Windows probe recovered an offscreen test window at 150% DPI without activation or changing its size and pin state. Simulated cases cover gaps and negative coordinates. Physical hot unplug and mixed-DPI dragging remain unverified.

Source · [placement.rs](../../ui/src/detached/placement.rs) · `842bed0` · `8d6936d`

Related cases · [004](004-detached-geometry-echo.md)
