# 让扩展包条件与引擎保持一致

[English](be156f1a-a3d5-4f3e-b00f-d6803a8a1eb9-package-condition-types.md) | 中文

## 故障现象

[本地扩展包](../packages.zh.md)的操作发现测试报错 `Invalid condition 'mouseTarget'`。[离线清单检查工具](../../tools/packages.py)的条件键列表落后于[共享条件解析器](../../protocol/src/conditions.rs)。测试也把尚未标注类型的新键一律当成了布尔值。

## 修复与验证

我们将 `mouseTarget` 和 `snap_mode` 登记为必须参与比较的字符串，将 `snap` 和 `snap_bypassed` 登记为布尔值。扩展协议时，应先核对 `VALIDATION_CONTEXT` 中的操作数类型，再同步更新离线检查工具和[扩展包测试](../../tools/test_packages.py)。

修复前，新增测试中的合法表达式被拒绝。修复后，Windows 上的 19 项通用包测试和 7 项 [Rust 扩展包测试](../../tools/test_rust_packages.py)全部通过。隔离引擎发现了升级后的操作，其条件同时使用了这四个键。测试也验证了单独使用字符串键和错误的布尔比较都会被拒绝。尚未在桌面端验证实际鼠标手势和吸附行为。
