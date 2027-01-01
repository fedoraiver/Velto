# 卷帘点击误操作其他音符或编辑区

[English](fc6c38a2-de85-4b02-b158-8989434a8a2d-roll-delete-target.md) | 中文

## 症状与复现

FL Studio 工作流要求键盘预设也支持鼠标操作。复现时，选中一个音符，将指针移到另一个音符实例上。再试着右击空白处。

## 原因与修复

全局擦除开关无法表达仅卷帘生效的操作。按编辑区、窗口、对象和工具解析有效手势，用命中实例的 ID 编辑。拖动或换对象点击不能凑成双击。

## 验证与边界

内置预设在停靠和分离卷帘的测试通过。`tools/input_presets_tests.py` 用临时工程验证编辑及一次撤销。另查编排命中、菜单和明确清空。未播放音符。

核对位置 · [mouse_bindings.rs](../../ui/src/arrangement/tests/mouse_bindings.rs) · `4511174` · `9c528d2`

相关案例 · [重启后已清空的快捷键又出现](d74f911f-34bf-4467-8e41-96e05d319522-cleared-shortcuts-return.zh.md) · [折叠音阶下拖动和弦破坏可见间隔](d69612d2-9d0f-4fa9-918f-d666c08ac9f7-folded-chord-drag.zh.md)

## 显式选区和空白单击

全选原先建立了隐式选区，移走指针后可能看不到高亮。FL Studio 的空白点击绑定还会在已有选区时创建音符。[钢琴卷帘](../../ui/src/arrangement/piano.rs)现在把全选记作显式选区，并在菜单提供取消选择音符。使用选择工具时，单击空白会先清除显式选区，不创建音符也不移动播放头。下一次独立单击按当前配置执行。悬停仍只提供隐式目标。

[悬停测试](../../ui/src/arrangement/tests/piano_hover.rs)和[模拟点击](../../ui/src/arrangement/tests/mouse_bindings.rs)均已通过，包括停靠和分离视图中的菜单全选及取消选择。未测试原生指针输入。
