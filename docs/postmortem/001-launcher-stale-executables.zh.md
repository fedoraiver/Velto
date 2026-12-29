# 001 · 构建成功后仍看不到新控件

[English](001-launcher-stale-executables.md) | 中文

## 症状与复现

隔离目录中的界面已有指针设置，正常启动后却找不到。先对照运行中的引擎、界面和 CLI 路径、`--build-info` 与当前工作树。只看提交号会漏掉未提交的资源修改。

## 原因与修复

启动器曾把 `target/debug` 下存在可执行文件当成版本已更新的证据。常规启动时用锁定依赖增量构建，取 Cargo 返回的路径，核对整套构建身份后再发布到 `target/use`。指定 `-UseExisting` 时直接验证并复用运行副本，不调用 Cargo。失败时保留原副本并报告错误。

## 验证与边界

启动器测试保留旧程序，验证只选本次构建，并覆盖无改动复用和混用版本。再从实际界面程序中查找两条指针编辑器文案。字符串只能证明内容已编入程序，不能证明实际显示效果。

核对位置 · [Velto-Build.ps1](../../tools/Velto-Build.ps1) · `ea9131a` · `47cb7f2` · `19c87a3`

相关案例 · [002](002-occupied-engine-port.zh.md) · [003](003-missing-vst3-bridge.zh.md) · [036](036-cargo-shared-intermediate-lock.zh.md) · [040](040-staged-deployment-lock.zh.md)
