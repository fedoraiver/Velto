# 仅凭 ABI 8 导出符号无法确认 Cocoa 编辑器支持

[English](d333842f-beb0-401f-a44c-99a427a2ab13-macos-editor-capability.md) | 中文

## 触发条件和症状

**需求变更。** 为 macOS 插件宿主增加原生视图时，需要分别判断每种格式的能力。原先的无界面桥接库按设计拒绝编辑器调用。未观察到已发布的 Mac 版本错误声明支持。

**集成风险。** 在无界面的 ABI 8 库中，[桥接库预检](../../engine/src/plugins/host/bridge.rs)也能找到全部四个必需的导出符号。如果据此判断存在编辑器，就会向用户提供无法打开的视图，桌面可能会一直等待桥接库无法提供的图像。

## 原因和修正

预检可以确认架构和入口点，无法区分同一个编辑器导出函数的两种实现。在工作进程能确认此能力并获得单独授权之前，保持 [VST3 门禁](../../engine/src/plugins/host/mod.rs)关闭。[能力报告](../../engine/src/automation/mod.rs)只列出已接入的 Cocoa 编辑器格式。[IPC 接收端](../../engine/src/plugins/host/ipc.rs)拒绝 VST3 视图声明，并检查其他格式的打开授权、尺寸和键盘归属。当时的修复保留了私有协议版本 21 和 VST3 ABI 8。[后续的音符布局变更](2e217b91-7944-4692-ad78-c560963d9055-note-layout-version.zh.md)要求使用协议版本 22 和 ABI 9。

## 验证和待办

在 Darwin arm64 上，引擎、桌面和本地库的锁定依赖离线构建通过。按完整名称运行的测试 `macos_native_capabilities_do_not_advertise_unavailable_editors` 和 [`cocoa_reply_needs_approval_matching_focus_and_live_metrics`](../../engine/src/plugins/host/ipc/tests.rs) 均使用合成元数据，结果通过，覆盖了尚未打开窗口就声明支持 VST3 编辑器的情况。

[桥接实现](../../engine/src/plugins/host/native/editor_mac.mm)尚未使用指定版本的 SDK 构建。启用前需要获得明确的能力证据，将工作进程持有的窗口接入放置和授权流程，并在 Mac 上验证拒绝、附加、焦点和销毁行为。[Cocoa 编辑器检查](../macos-plugin-editor.zh.md)不运行厂商视图。
