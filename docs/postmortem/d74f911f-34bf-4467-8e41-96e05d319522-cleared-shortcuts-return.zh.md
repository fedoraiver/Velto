# 重启后已清空的快捷键又出现

[English](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.md) | 中文

## 症状与复现

用户移除动作后仍可能看到默认提示或触发操作。分别测试空列表和缺少该字段的设置。

## 原因与修复

回退逻辑可能重新插入工厂条目，或绕过绑定查询。解析继承的预设时仍要读取工厂定义，再应用用户保存的改绑和移除记录，保留显式清空的列表。仅在缺少配置或用户明确要求重置时才用默认值初始化绑定。触发、菜单提示和框架快捷操作都必须遵循同一份有效绑定。

## 关闭浮窗的需求变更

默认每按一次 Esc，按激活顺序从后往前关闭一个浮窗。用户可以在九套预设中的任一套改绑或移除 `velto.close_last_floating_window`。如果对话框直接响应 Esc，就会绕过用户的设置。如果先过滤命令再裁决按键冲突，拖动时还可能触发同键的低优先级动作。[快捷键解析器](../../ui/src/actions.rs)先按优先级确定生效的绑定，再判断当前交互是否允许执行。

[桌面端](../../ui/src/floating.rs)在动作触发时记录目标，绘制结束后再次核对。依次激活 A、B、C，再激活 A，连续按三次会依次关闭 A、C、B。目标受保护或已经消失时，本次请求就此结束。清空设置搜索后，即使 egui 重新布局，设置窗口也会保持激活。[分离面板会回到原组](eaf227d8-4c52-44b0-8638-5fbab15fe91d-detached-tab-position.zh.md)。

在 Windows x64 上复测 `b18e3b20` 时，2 项[预设测试](../../protocol/src/keyboard/presets/tests.rs)、28 项无头界面测试和 17 项键盘资源检查全部通过。[浮窗测试](../../ui/src/floating/tests.rs)覆盖焦点顺序、输入优先权、草稿保护和搜索。[绑定测试](../../ui/src/keyboard/tests/customization.rs)核对重新加载改绑或清空的键位表后，提示和实际触发是否一致。[插件测试](../../ui/src/wrapper/tests.rs)使用模拟视图，尚未实测系统焦点切换和真实厂商插件窗口。

## 在设置中查找快捷键

**需求变更。** 搜索需要找出每条快捷键在什么情况下能触发对应的操作。全局只保留一个同键操作会漏掉在不同面板生效的绑定。列出所有已保存的行又会显示被禁用、被覆盖或已撤权的绑定。只按操作名跳转还可能打开错误的键盘层。

[搜索目录](../../ui/src/preferences/catalog/bindings.rs)按键盘层和首个按键组合分组，检查[生效条件](../../protocol/src/conditions.rs)和扩展权限，再用快捷键解析器找出实际生效的绑定。[键盘编辑器](../../ui/src/keyboard/editor.rs)定位到匹配的键盘层，若有正在编辑的绑定，等编辑结束再切换。未绑定的操作仍可按名称查找。

Windows x64 上的[目录测试](../../ui/src/preferences/catalog/tests.rs)覆盖互斥的面板条件、多步组合键、显式移除和撤权。[重启检查](../../ui/src/keyboard/tests/customization.rs)使用[临时引擎会话](../../tools/e2e.py)读回的两份设置快照，验证通过。自定义组合键在满足已保存的条件时会打开混音台。显式清空再重启后，该按键既不会触发操作，也不会显示提示。[打开搜索](ca45fd8a-7a25-49ae-9d1c-929a7c42fa46-settings-search-side-effects.zh.md)时的文字输入和焦点另有检查。

## 验证与边界

`empty_disabled_reordered_and_missing_are_distinct` 覆盖空列表、禁用、重排和缺省。重开后还要核对实际触发与提示，仅做 JSON 往返无法发现框架旁路。

核对位置 · [keyboard.json](../../assets/keyboard.json) · `fc18959`

相关案例 · [切换预设后演奏层丢失或残留旧命令](d0be486e-cdd5-4d39-849c-9972fb9989e4-masked-performance-layer.zh.md) · [未改鼠标绑定却被 MCP 权限检查拒绝](41b642f5-58d9-44ac-98bc-bf4fea0075ca-legacy-mouse-permission-diff.zh.md) · [卷帘点击误操作其他音符或编辑区](fc6c38a2-de85-4b02-b158-8989434a8a2d-roll-delete-target.zh.md)
