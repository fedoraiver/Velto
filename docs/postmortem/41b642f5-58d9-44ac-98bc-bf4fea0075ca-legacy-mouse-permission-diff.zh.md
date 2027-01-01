# 未改鼠标绑定却被 MCP 权限检查拒绝

[English](41b642f5-58d9-44ac-98bc-bf4fea0075ca-legacy-mouse-permission-diff.md) | 中文

## 症状与复现

如果已保存的桌面设置包含缺少部分字段的旧版私有鼠标绑定，即使客户端只修改键盘设置，引擎也可能拒绝该请求。

## 原因与修复

直接比较补齐后的新行和稀疏旧 JSON，会把迁移误判成新增私有绑定。先规范化两边，再比较。允许原样保留旧行，不授予新增或修改该行的权限。

## 验证与边界

`mcp_can_migrate_unchanged_private_mouse_rows_but_cannot_rebind_them` 通过。配对验证允许迁移、拒绝改绑，拒绝后检查设置版本和文件。工程撤销栈应独立。

核对位置 · [tests.rs](../../engine/src/automation/keymaps/tests.rs) · `8c5e2c4`

相关案例 · [重启后已清空的快捷键又出现](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.zh.md)

## 取消旧手势迁移后的更正

`f8ec00e` 删除了将 `gestures.double_click_draw` 转换为鼠标绑定的逻辑。未保存列表且未选择鼠标预设时使用默认绑定。只改键盘时保留显式保存的鼠标绑定，包括空列表。首次写入 `keymaps` 时，[权限检查](../../engine/src/automation/keymaps.rs)仍会按与拟写入行相同的规则为已有的稀疏行补齐 ID 和默认值，再进行比较。

[现行测试](../../engine/src/automation/keymaps/tests.rs)分别覆盖这两种行为。`missing_explicit_and_empty_mouse_rows_survive_keyboard_writes_and_restart` 检查重启前后列表缺失、显式指定和显式清空三种情况。`mcp_can_preserve_unchanged_private_mouse_rows_but_cannot_rebind_them` 验证允许修改键盘绑定，拒绝鼠标改绑后设置保持不变。
