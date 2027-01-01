# 轨道组预览可能漏掉成员变化

[English](62eb8ce7-77ac-4f17-ab80-1c84e1ed49ee-track-group-merge-dependencies.md) | 中文

## 触发条件与原因

预览打开 A 的独奏，另行将联动成员 B 静音，再确认预览。此时重放请求会清除预览时还没有的静音。相对调整前，其他成员的初始增益或声像变化也会引起类似问题。普通合并可能跳过请求未指名的轨道上的这些行。托管合并只跟踪显式目标，漏掉了其他成员的控件。

## 修复

[收集依赖](../../engine/src/session/merge/dependencies.rs)时，对每个启用联动的组和请求字段组合只访问一次。普通轨道比较纳入相对调整涉及的轨道。[托管比较](../../engine/src/session/merge/objects.rs)对颜色纳入成员轨道，对相对调整纳入对应参数，对任一开关都纳入两个开关行。确认时还要重新检查[当前权限](cafbb9c9-0358-4668-acff-ea350dad8942-track-group-permissions.zh.md)。

## 验证与范围

[合并回归](../../engine/src/session/merge/tests.rs)已通过，覆盖增益、声像、颜色、两种隐式开关清除和暂停状态变化。暂停联动的成员和本轨自动化点保持独立。[托管重放测试](../../engine/src/session/participants/track_groups.rs)中，其他成员刚被静音时返回 `conflict`，新增成员超出权限时返回 `denied`。两次拒绝都未改变临时文件、文档或历史。测试在本地交错提交命令，未验证联网客户端并发。
