# 测试能编译，基准示例却无法分发命令

[English](fe0e2c57-f753-46d7-bba9-5a73101db36a-benchmark-dispatch-visibility.md) | 中文

## 症状与复现

引入桌面私有通道后，基准示例仍调用仅测试构建可见的方法。只编译主程序发现不了示例错误。

## 原因与修复

示例在不同的编译上下文中引入引擎模块。改用正式连接分发入口，不传受信桌面身份。保留测试辅助方法的可见性限制。

## 验证与边界

集成时临时降低了本地引擎优化级别，`cargo check --workspace --all-targets --locked --offline -j 1` 通过。未执行基准或音频负载。

核对位置 · [benchmark.rs](../../engine/examples/benchmark.rs) · `1ca1e37`

相关案例 · [隔离 Cargo 输出后仍等待同一目录锁](5fafcd02-99bc-4299-b93c-7613e8afbe69-cargo-shared-intermediate-lock.zh.md)

## 嵌入引擎中的可见性

ARA 集成再次遇到模块层级差异。基准示例把引擎放在 `engine` 模块下，导致引擎程序中能解析的 `pub(in crate::audio)` 在示例里报 E0433。[离线授权](../../engine/src/audio/ara/offline.rs)和[宿主时钟](../../engine/src/audio/graph/hosted.rs)中的七处声明改用 `pub(in super::super)`。两种构建都将这些辅助接口限定在音频模块内。

在 Windows x64 上，提交 `1c2c0955` 将引擎开发构建的优化级别临时设为 0 后，通过了 `cargo test --workspace --locked --offline --no-run`。另行执行的 ARA 片段路由、工作进程启动、归档恢复与编辑器授权测试也在合成输入下通过。这些检查未测量基准性能，也未运行厂商插件。

## 示例中的 Apple 芯片平台模块

Apple 芯片平台的程序可以构建，但编译示例时出现 20 个 E0433 错误。麦克风、Core Audio、原生 Rust 快照和插件模块的可见范围使用了绝对路径。改用相对于外层模块的路径后，两种根模块下的可见边界一致。参见 [Core Audio](../../engine/src/audio/devices/coreaudio.rs) 和[私有快照](../../engine/src/scripts/rust/native/macos/snapshot.rs)。arm64 上离线锁定构建和 `cargo test --workspace --locked --offline --no-run` 均通过。未执行基准测试。
