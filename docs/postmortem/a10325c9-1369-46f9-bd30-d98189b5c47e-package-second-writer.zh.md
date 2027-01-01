# 另一会话能单独写入已解包工程

[English](a10325c9-1369-46f9-bd30-d98189b5c47e-package-second-writer.md) | 中文

## 症状与根因

以前，Velto 只锁定外层包，第二个会话仍能在启动或切换工程时打开内部的 `files/project.velto`。清理工作区时可能误删另一个写入方的工作文件。

## 修正

[工作区](../../engine/src/package_workspace.rs)持有内层工程锁直至清理完成。禁止在 `.veltopack.workspace` 内直接打开或新建工程，即使通过别名访问同一规范路径也要拒绝。恢复目录也遵守这一边界。

## 回归与边界

`explicit_open_is_exclusive_and_force_applies_only_once` 验证工作区互斥和内层工程锁。启动流程另取外层工程锁。[受管会话测试](../../tools/managed_session_tests.py)最初尝试在工作区内创建 `side.velto`。自 `9bfb043b` 起，它检查管理器是否拒绝在此处创建 `side.veltopack` 并保持原包不变。未验证拔除存储设备。
