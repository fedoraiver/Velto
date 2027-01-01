# 能添加 VST3 设备但宿主不可用

[English](a5f54cb7-36f8-4a4d-b33c-aeb1b3311b4a-missing-vst3-bridge.md) | 中文

## 症状与复现

可以选择并保存已安装的类，启动和开窗却被禁用。检查实际引擎目录对应的 `formats.vst3` 和 `format_diagnostics.vst3`。仅 CLAP 可用也会使 `available` 为真。

## 原因与修复

查找插件时读取元数据。在 Windows x64 上执行插件时，引擎所在目录还必须有匹配的 DLL。配套构建或校验桥接库与许可，核对架构和 ABI 导出，修复后刷新状态。不要从其他工作树按修改时间挑选 DLL。

## 验证与边界

SDK 桥已编译，静态导出检查、重复构建及模拟缺失和不匹配用例通过。未加载 DLL，不能据此认定 Hammond B-3X 或其他厂商插件兼容。

核对位置 · [Velto-Bridge.ps1](../../tools/Velto-Bridge.ps1) · `cb2c8cd` · `e1e4b42` · `1ca1e37`

相关案例 · [构建成功后仍看不到新控件](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.zh.md)
