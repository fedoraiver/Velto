# 双击设备名称没有打开编辑器

[English](9773a49b-f7ac-48ab-a5a4-5c498ab2f0b3-editor-label-double-click.md) | 中文

## 症状与复现

检查器标题和部分混音器标签原来只是文本。窗口较矮时，过长的槽位列表还可能盖住按钮，挡住第二击。

## 原因与修复

将显示的实例交给生效的 `plugin.open_editor` 手势和绑定修订号的公共请求。弹窗避开锚点。解绑或改绑后不能回退到写死的双击。

## 验证与边界

标题、共享乐器、未知首槽和长列表用例使用模拟输入。核对请求中的实例，并确认没有工程编辑。未验证真实厂商窗口聚焦。

核对位置 · [picker.rs](../../ui/src/plugins/placement/picker.rs) · `860dad6` · `c0bc86f`

相关案例 · [检查器把乐器加在效果器后面导致启动失败](04313295-06a1-4d47-9f4c-187444ff427a-inspector-instrument-position.zh.md) · [重启引擎后无法打开已保存的设备](2bbec8a1-febd-446f-932c-be801161fbbb-cold-plugin-catalog.zh.md)
