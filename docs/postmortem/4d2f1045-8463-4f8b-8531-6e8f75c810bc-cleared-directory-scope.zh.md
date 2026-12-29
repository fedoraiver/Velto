# 切换启动范围后已禁用的目录重新勾选

[English](4d2f1045-8463-4f8b-8531-6e8f75c810bc-cleared-directory-scope.md) | 中文

## 症状与根因

保存启动列表 B 会覆盖原来唯一记录的列表 A。对原始路径字符串计算摘要还会把 Windows 路径的大小写变化当作新配置。

## 修正

[目录偏好](../../engine/src/plugins/folders.rs)按规范化路径和格式组成的有序去重列表分别保存选择。空选择和未配置必须区分。重置时只删除当前范围。

## 回归与边界

`plugin_folders_keep_cleared_launch_scopes_separate_after_reopen` 清空 A，保存并重置 B，再用不同大小写和重复路径重开设置。只检查保存的选择，不打开模块。
