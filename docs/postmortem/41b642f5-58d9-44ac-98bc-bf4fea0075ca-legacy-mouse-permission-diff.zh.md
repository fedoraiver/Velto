# 未改鼠标绑定却被 MCP 权限检查拒绝

[English](41b642f5-58d9-44ac-98bc-bf4fea0075ca-legacy-mouse-permission-diff.md) | 中文

## 症状与复现

若旧桌面设置包含省略部分字段的私有鼠标行，客户端只改键盘也可能被拒绝。

## 原因与修复

直接比较补齐后的新行和稀疏旧 JSON，会把迁移误判成新增私有绑定。先规范化两边，再比较。允许原样保留旧行，不授予新增或修改该行的权限。

## 验证与边界

`mcp_can_migrate_unchanged_private_mouse_rows_but_cannot_rebind_them` 通过。配对验证允许迁移、拒绝改绑，拒绝后检查设置版本和文件。工程撤销栈应独立。

核对位置 · [tests.rs](../../engine/src/automation/keymaps/tests.rs) · `8c5e2c4`

相关案例 · [重启后已清空的快捷键又出现](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.zh.md)
