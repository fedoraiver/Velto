# 033 · 把编辑器忙误报成不支持原生界面

[English](033-editor-busy-error.md) | 中文

## 症状与复现

上一个请求仍在等待时再次请求开窗，旧提示会让人以为插件没有原生界面。

## 原因与修复

先按回复代码和阶段分类，再选择提示并保留原始原因。忙时提示等待，不支持时指向参数页，过期回复不能开窗。宿主失败另给重载提示。

## 验证与边界

`busy_editor_does_not_imply_an_unsupported_view` 对照忙碌和不支持两种回复。过期代次测试检查请求不会误指其他实例。未测厂商特有诊断。

核对位置 · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

相关案例 · [032](032-missed-worker-failure.zh.md) · [034](034-second-placement-cancels-first.zh.md)
