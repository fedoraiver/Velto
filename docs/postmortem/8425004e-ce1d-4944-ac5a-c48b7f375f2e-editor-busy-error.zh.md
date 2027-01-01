# 把编辑器忙误报成不支持原生界面

[English](8425004e-ce1d-4944-ac5a-c48b7f375f2e-editor-busy-error.md) | 中文

## 症状与复现

上一个请求仍在等待时再次请求开窗，旧提示会让人以为插件没有原生界面。

## 原因与修复

先按回复代码和阶段分类，再选择提示并保留原始原因。编辑器忙时提示用户等待，不支持原生视图时提供参数页入口。过期回复不能打开编辑器。宿主故障另有重新加载提示。

## 验证与边界

`busy_editor_does_not_imply_an_unsupported_view` 对照忙碌和不支持两种回复。过期代次测试检查请求不会误指其他实例。未测厂商特有诊断。

核对位置 · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

相关案例 · [收起检查器后无法得知宿主故障](3c22084d-8299-4287-9946-d58bb4def2d0-missed-worker-failure.zh.md) · [添加第二台设备取消了第一台的待开窗口](779f680f-605c-40d8-9bfa-1766abf6a37a-second-placement-cancels-first.zh.md)
