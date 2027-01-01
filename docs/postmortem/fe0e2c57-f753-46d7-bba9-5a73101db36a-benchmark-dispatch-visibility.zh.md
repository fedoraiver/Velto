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

## 跨模块的导出参数校验

在 Apple 芯片平台上，提交 `d843888c` 接入导出编码器后，编译[基准示例](../../engine/examples/benchmark.rs)时报 E0603。示例将 `audio` 放在 `crate::engine` 下，却将 `session` 保留在 crate 根。在这种布局中，[校验函数](../../engine/src/audio/codecs.rs)上的 `pub(in super::super)` 只允许 `engine` 内部访问，`session` 中的[导出队列](../../engine/src/exports.rs)无法调用它。

应逐个编译目标核对定义和调用方的位置。提交 `8a801398` 只将 `validate` 的可见范围扩大到当前 crate，编码器和输出特征维持原范围。Windows x64 和 macOS arm64 使用同一份锁文件，两端均以 `--offline --locked` 通过含示例的测试编译以及引擎、协议和界面的普通构建。两端各通过 9 项引擎检查和 4 项无窗界面检查，覆盖命令目录和格式约束、帧数、进度及队列元数据。未运行基准示例或音频编解码器。编码成品、实际写出时的取消行为和第三方解码兼容性仍待验证。

## 嵌入引擎中的电平表

[基准示例](../../engine/examples/benchmark.rs)将电平表代码放在 `engine::audio` 下。[`LevelMeters` 和六个方法](../../engine/src/audio/graph/levels.rs)的可见性限制 `pub(in crate::audio)` 假定了引擎二进制程序的模块布局。这七处声明均位于 `audio::graph::levels`，调用方也都在 `audio` 内。提交 `e28c2667` 改用 `pub(in super::super)`，在两种布局下都维持了这一边界。

在 macOS arm64 上，提交 `d1f6d29f` 通过 `cargo test --no-run -p velto-engine -p velto-ui -p velto-protocol --offline --locked` 编译了示例。九项电平检查使用合成报告、权限元数据和无窗混音器，均通过。未运行基准示例、音频处理或设备回调。

## 在基准模块中核对主文件

[工作进程的二进制文件保护](../../engine/src/plugins/host/worker/binaries.rs)用宿主绝对模块路径时再次出现同一错误。现在两种布局都按外层模块限定可见性。[合成映像检查](../../engine/src/plugins/host/worker/binaries/tests.rs)覆盖当前文件身份、重复槽位、字节变化和替换。检查无法确认依赖项身份，也不能证明 VST3 在初始化前完成核验。

Windows x64 引擎程序与基准示例已一起编译通过。六条合成映像测试全部通过，未运行示例。
