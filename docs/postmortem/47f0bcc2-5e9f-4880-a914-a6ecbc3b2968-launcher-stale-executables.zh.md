# 构建成功后仍看不到新控件

[English](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.md) | 中文

## 症状与复现

隔离目录中的界面已有指针设置，正常启动后却找不到。先对照运行中的引擎、界面和 CLI 路径、`--build-info` 与当前工作树。只看提交号会漏掉未提交的资源修改。

## 原因与修复

启动器曾把 `target/debug` 下存在可执行文件当成版本已更新的证据。常规启动时用锁定依赖增量构建，取 Cargo 返回的路径，核对整套构建身份后再发布到 `target/use`。指定 `-UseExisting` 时直接验证并复用运行副本，不调用 Cargo。失败时保留原副本并报告错误。

## 验证与边界

启动器测试保留旧程序，验证只选本次构建，并覆盖无改动复用和混用版本。再从实际界面程序中查找两条指针编辑器文案。字符串只能证明内容已编入程序，不能证明实际显示效果。

核对位置 · [Velto-Build.ps1](../../tools/Velto-Build.ps1) · `ea9131a` · `47cb7f2` · `19c87a3`

相关案例 · [关闭界面后端口仍被占用](c8852ae3-6894-48b0-8765-0fcdf217169c-occupied-engine-port.zh.md) · [能添加 VST3 设备但宿主不可用](a5f54cb7-36f8-4a4d-b33c-aeb1b3311b4a-missing-vst3-bridge.zh.md) · [隔离 Cargo 输出后仍等待同一目录锁](5fafcd02-99bc-4299-b93c-7613e8afbe69-cargo-shared-intermediate-lock.zh.md) · [Windows 拒绝移动已验证的暂存目录](4b64e7c6-f7f2-4a43-a92c-3b36f9020108-staged-deployment-lock.zh.md)
