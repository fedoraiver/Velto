# T3 准备 Velto 工作树时反复检出 VST3 SDK

[English](8d37eca4-b105-48f2-bd79-5cb26dbc6402-repeated-vst3-sdk-checkouts.md) | 中文

## 症状与根因

创建独立 Velto 工作树时，尚未开始编译就已耗时很长。T3 自动将 `target/vst3sdk` 下嵌套的 Git 仓库识别为项目的额外仓库。准备工作树时连带检出了 SDK 内容，其中仅 `doc` 子模块每份就约占 265 MiB。桥接构建原先默认使用这个本地路径，而[构建所锁定的依赖](../../engine/src/plugins/host/native/CMakeLists.txt)并不需要 `doc`。

## 修正

提交 `25a09bb` 将 `target/vst3sdk` 加入 [t3.json](../../t3.json) 的 `ignoreRepositories`。[为当前用户安装 SDK 的脚本](../../tools/Install-VeltoVst3Sdk.ps1)从 CMake 读取 SDK 和子模块的锁定版本，在指定版本的 SDK 下仅拉取 `base`、`cmake`、`pluginterfaces` 和 `public.sdk`，核对版本、工作区是否干净以及许可文件后才将安装目录移到正式位置。

从 `3045796` 起，[桥接构建脚本](../../tools/Velto-Bridge.ps1)优先使用非空白的 `VST3_SDK`，否则使用 `%LOCALAPPDATA%/Velto/SDKs/vst3sdk-3.8.1-build-84`。各工作树共享 SDK 源码，各自在 `target/velto-vst3` 下保留 CMake 构建目录，并为各自的安装目标暂存 DLL 和许可文件。

## 验证与边界

实测创建独立 T3 工作树时未手动覆盖 `repositories`，新树中没有 `target/vst3sdk`，原 SDK 登记的工作树仍为 68 个。验证仓库自动发现时应同时核对这两项。显式指定仓库列表可能绕过待验证的行为。

使用外部锁定版本的 SDK 经 MSVC 编译并成功安装了 x64 桥接库。静态检查确认许可文件和当时必需的三个导出项均符合要求，分别为 `velto_vst3_api`、`velto_vst3_abi_6` 和 `velto_vst3_editor_window_v1`。[Test-SharedBridgeSdk](../../tools/test_velto_bridge.ps1) 用模拟输入覆盖独立构建目录和暂存安装流程。这些检查无法确定创建工作树的耗时上限，也未验证真实插件的运行兼容性。

相关案例 · [能添加 VST3 设备但宿主不可用](a5f54cb7-36f8-4a4d-b33c-aeb1b3311b4a-missing-vst3-bridge.zh.md)
