# 014 · 卷帘点击误操作其他音符或编辑区

[English](014-roll-delete-target.md) | 中文

## 症状与复现

FL 工作流在键盘预设之外新增了鼠标需求。复现时选中一个音符，指向另一个出现实例，另测空白处右击。

## 原因与修复

全局擦除开关无法表达仅卷帘生效的操作。按编辑区、窗口、对象和工具解析有效手势，用命中实例的 ID 编辑。拖动或换对象点击不能凑成双击。

## 验证与边界

内置预设在停靠和分离卷帘的测试通过。`tools/input_presets_tests.py` 用临时工程验证编辑及一次撤销。另查编排命中、菜单和明确清空。未播放音符。

核对位置 · [mouse_bindings.rs](../../ui/src/arrangement/tests/mouse_bindings.rs) · `4511174` · `9c528d2`

相关案例 · [011](011-cleared-shortcuts-return.zh.md) · [016](016-folded-chord-drag.zh.md)
