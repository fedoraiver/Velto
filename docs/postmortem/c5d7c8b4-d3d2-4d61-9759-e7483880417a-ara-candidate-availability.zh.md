# 让 ARA 候选列表与实际启动条件保持一致

[English](c5d7c8b4-d3d2-4d61-9759-e7483880417a-ara-candidate-availability.md) | 中文

## 触发条件与表现

在 Apple 芯片 Mac 上，即使引擎会拒绝所有选择，只要当前 VST3 目录有效，ARA 选择器就可能列出候选插件。已有绑定还会显示可用的 **打开 ARA 编辑器** 和 **启用 ARA** 按钮。更换模块或刷新目录都无法补足平台缺失的能力。

## 原因

[会话](../../engine/src/session/ara.rs)只根据目录元数据列出插件类。[宿主](../../engine/src/plugins/host/ara.rs)到解析设备时才拒绝 macOS 请求，而且该条件排除了测试构建。因此，采用模拟授权的测试可以显示可用的选择器，生产构建却始终拒绝启动。无法打开视图的桥接库也可能导出 ABI 8 的编辑器符号。

## 修正

在报告状态、申请授权前、冻结启用的文档时，以及工作进程启动的两端检查可用性。列出候选插件和解析目标时共用同一套目录筛选条件。缺少前置条件时，报告原因并返回空候选列表。[面板](../../ui/src/wrapper/ara/controls.rs)隐藏选择器、禁用启动操作，同时保留旁通和确认移除。

**范围变更。** [Apple 芯片 Mac 的文档工作进程](../macos-ara.zh.md)增加了源素材传递与可选的 ARA 桥接路径。原生编辑器集成和本机授权仍是前置条件。本次修复的缺陷是可用性提示误导了用户。

## 验证与待验事项

以下检查在 arm64 macOS 上使用合成数据通过。

- [会话测试](../../engine/src/session/ara/tests.rs)中的 `macos_ara_status_and_requests_use_the_same_production_gate` 不使用模拟授权。它检查空候选列表，并确认打开、嵌入、启用和冻结均返回相同的拒绝原因。修订号、历史和临时工程文件保持不变。旁通后的绑定无需导出工作进程。
- [宿主测试](../../engine/src/plugins/host/ara.rs)中的 `macos_ara_requires_all_direct_exports_in_the_same_arm64_bridge` 只检查合成的 Mach-O 字节。移除任一必需导出符号都会使检查失败。
- [无窗面板测试](../../ui/src/wrapper/ara/tests.rs)中的 `ara_unavailable_hides_picker_but_keeps_bypass_and_removal` 模拟点击并逐项核对进入队列的命令。

这些检查无法证明 SDK 兼容性或原生运行成功。真实编辑器、授权对话框、插件状态恢复、播放、离线渲染以及 Windows 均未验证。
