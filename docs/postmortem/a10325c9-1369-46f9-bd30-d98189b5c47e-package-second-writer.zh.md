# 另一会话能单独写入已解包工程

[English](a10325c9-1369-46f9-bd30-d98189b5c47e-package-second-writer.md) | 中文

## 症状与根因

只锁外层包时，普通启动和切换工程仍可打开内部 `files/project.velto`，清理甚至可能移除另一写者的工作文件。

## 修正

[工作区](../../engine/src/package_workspace.rs) 持有内层工程锁直至清理完成。拒绝直接打开或在 `.veltopack.workspace` 内新建工程，检查规范路径别名。恢复目录也遵守这一边界。

## 回归与边界

`explicit_open_is_exclusive_and_force_applies_only_once` 验证工作区互斥和内层工程锁。启动流程另取外层工程锁。受管会话测试尝试在工作区内创建 `side.velto`。未验证拔除存储设备。
