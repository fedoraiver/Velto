# 011 · 重启后已清空的快捷键又出现

[English](011-cleared-shortcuts-return.md) | 中文

## 症状与复现

用户移除动作后仍可能看到默认提示或触发操作。分别测试空列表和缺少该字段的设置。

## 原因与修复

回退逻辑可能重新插入工厂条目，或绕过绑定查询。解析继承的预设时仍要读取工厂定义，再应用用户保存的改绑和移除记录，保留显式清空的列表。仅在缺少配置或用户明确要求重置时才用默认值初始化绑定。触发、菜单提示和框架快捷操作都必须遵循同一份有效绑定。

## 验证与边界

`empty_disabled_reordered_and_missing_are_distinct` 覆盖空列表、禁用、重排和缺省。重开后还要核对实际触发与提示，仅做 JSON 往返无法发现框架旁路。

核对位置 · [keyboard.json](../../assets/keyboard.json) · `fc18959`

相关案例 · [012](012-masked-performance-layer.zh.md) · [013](013-legacy-mouse-permission-diff.zh.md) · [014](014-roll-delete-target.zh.md)
