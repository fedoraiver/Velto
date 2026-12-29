# 031 · 双击设备名称没有打开编辑器

[English](031-editor-label-double-click.md) | 中文

## 症状与复现

检查器标题和部分混音器标签原来只是文本。窗口较矮时，过长的槽位列表还可能盖住按钮，挡住第二击。

## 原因与修复

将显示的实例交给生效的 `plugin.open_editor` 手势和绑定修订号的公共请求。弹窗避开锚点。解绑或改绑后不能回退到写死的双击。

## 验证与边界

标题、共享乐器、未知首槽和长列表用例使用模拟输入。核对请求中的实例，并确认没有工程编辑。未验证真实厂商窗口聚焦。

核对位置 · [picker.rs](../../ui/src/plugins/placement/picker.rs) · `860dad6` · `c0bc86f`

相关案例 · [028](028-inspector-instrument-position.zh.md) · [030](030-cold-plugin-catalog.zh.md)
