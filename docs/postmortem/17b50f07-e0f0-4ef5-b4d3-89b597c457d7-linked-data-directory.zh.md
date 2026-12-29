# 数据目录被列为加载失败的插件

[English](17b50f07-e0f0-4ef5-b4d3-89b597c457d7-linked-data-directory.md) | 中文

## 症状与复现

Windows 上的 VST 搜索目录可能包含指向其他位置的目录联接，例如 `SurgeXTData`。诊断乐器之前，先检查带链接警告的条目有没有指纹和处理器类。

## 原因与修复

查找逻辑把拒绝访问的所有链接都列为失败模块。读取目录项本身的属性，递归时跳过指向辅助数据的链接。用户指定的根目录和具有相应插件扩展名的候选模块如果是链接，仍报告错误。全程不进入链接目标。

## 验证与限制

用例 `linked_support_entries_do_not_create_failed_modules` 和 `linked_roots_and_plugin_candidates_remain_unscannable_errors` 覆盖分类判断。未查找本机插件目录或扫描真实插件。

源码 · [discovery.rs](../../engine/src/plugins/discovery.rs) · `8ca83a7`
