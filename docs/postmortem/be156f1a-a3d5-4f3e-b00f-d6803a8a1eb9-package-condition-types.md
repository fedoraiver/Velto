# Keep package conditions in sync with the engine

English | [中文](be156f1a-a3d5-4f3e-b00f-d6803a8a1eb9-package-condition-types.zh.md)

## What failed

The [local package](../packages.md) discovery test stopped at `Invalid condition 'mouseTarget'`. The offline [manifest checker](../../tools/packages.py) used an older list of keys than the [shared condition parser](../../protocol/src/conditions.rs). The test also treated newly advertised keys as booleans unless it already knew their types.

## Correction and verification

We added `mouseTarget` and `snap_mode` as strings that require a comparison, and `snap` and `snap_bypassed` as booleans. When extending the protocol, check the operand type in `VALIDATION_CONTEXT` and update both the offline checker and the [package tests](../../tools/test_packages.py).

Before the fix, the new test rejected a valid expression. Afterward, all 19 package tests and all 7 [Rust package tests](../../tools/test_rust_packages.py) passed on Windows. The isolated engine discovered an upgraded action using all four keys. The tests also rejected bare string keys and invalid boolean comparisons. They did not exercise physical mouse gestures or snapping in the desktop.
