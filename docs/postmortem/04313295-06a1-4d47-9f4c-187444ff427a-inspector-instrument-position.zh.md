# 检查器把乐器加在效果器后面导致启动失败

[English](04313295-06a1-4d47-9f4c-187444ff427a-inspector-instrument-position.md) | 中文

## 症状与复现

先放效果器，再通过检查器添加乐器。即使宿主拒绝非首位的乐器，文本编辑仍可能成功。

## 原因与修复

检查器曾沿用默认追加，和其他入口不同。目录选择统一经过放置校验。在合适的源轨首位插入乐器，效果器追加，未知角色询问用途，替换限定到选中实例。保留手动离线占位。

## 验证与边界

`inspector_catalog_uses_slot_rules_and_reviews_unknown_roles_and_replacements` 核对计划。还应检查启动队列如何处理添加操作的回复。测试没有启动原生实例。

核对位置 · [placement.rs](../../ui/src/plugins/placement.rs) · `c0bc86f`

相关案例 · [首位插入乐器后运行中的效果器组被撤下](e88da53d-e49d-468f-b0ba-9fbc063484aa-effect-group-shift.zh.md) · [双击设备名称没有打开编辑器](9773a49b-f7ac-48ab-a5a4-5c498ab2f0b3-editor-label-double-click.zh.md)
