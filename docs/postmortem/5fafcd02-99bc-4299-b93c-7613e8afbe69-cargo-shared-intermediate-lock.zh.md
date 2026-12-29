# 隔离 Cargo 输出后仍等待同一目录锁

[English](5fafcd02-99bc-4299-b93c-7613e8afbe69-cargo-shared-intermediate-lock.md) | 中文

## 症状与复现

工作树已有独立目标目录，却仍在等构建锁。怀疑死锁前，先同时核对实际中间目录和可执行文件目录。

## 原因与修复

机器级构建目录配置独立于 `CARGO_TARGET_DIR` 重定向中间文件。独立工作树分别设置 `CARGO_BUILD_BUILD_DIR`。大型构建串行，尽量共用一次集成测试构建。只隔离目录不能消除 CPU 争用。

## 验证与边界

启动器测试核对默认路径、覆盖和环境变量恢复。集成时排队的检查在构建锁释放后继续运行。中断前先比较对象文件进度和 CPU 时间，耗时受机器负载影响。

核对位置 · [Velto-Build.ps1](../../tools/Velto-Build.ps1) · `19c87a3`

相关案例 · [构建成功后仍看不到新控件](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.zh.md) · [测试能编译，基准示例却无法分发命令](fe0e2c57-f753-46d7-bba9-5a73101db36a-benchmark-dispatch-visibility.zh.md) · [任务失败通知掩盖已合入或可恢复的工作](d6330aa2-c3bc-4a4d-8c62-0f972ff57f2c-interrupted-worktree-recovery.zh.md)
