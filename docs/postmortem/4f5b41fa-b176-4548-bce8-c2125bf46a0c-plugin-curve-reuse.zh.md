# 复用曲线时漏检目标权限

[English](4f5b41fa-b176-4548-bce8-c2125bf46a0c-plugin-curve-reuse.md) | 中文

## 症状与原因

把保留的曲线放到插件参数上时，可能绕过直接添加曲线实例的权限检查。仅检查已存资源的类型会漏掉调用者提供的目标。

## 修正

[参与者权限检查](../../engine/src/session/participants/local.rs)还原请求中的曲线放置操作并校验实际目标。[脚本检查](../../engine/src/automation/mod.rs)对插件目标要求 `plugins.write`，普通参数沿用原有要求。

## 验证与限制

`script_curve_reuse_requires_plugin_write_only_for_plugin_targets` 和参与者权限测试已使用模拟数据通过。未打开任何插件二进制文件。
