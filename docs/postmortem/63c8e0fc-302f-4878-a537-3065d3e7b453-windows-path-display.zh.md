# Windows 工程路径显示了扩展长度前缀

[English](63c8e0fc-302f-4878-a537-3065d3e7b453-windows-path-display.md) | 中文

## 症状与根因

鼠标悬停在已打开的 Sketch 工程标题上时，提示中的盘符前出现了 Windows 扩展长度路径前缀。会话列表和其他面板也可能显示此前缀。在 Windows 上，[Manager](../../manager/src/manager.rs) 和[工程包工作区](../../engine/src/package_workspace.rs) 规范化路径时可能返回这种格式。[标题栏](../../ui/src/titlebar.rs)和[会话列表](../../ui/src/sessions/manager.rs)直接显示了返回的字符串。

## 修正与验证

显示已解析路径的标签、悬停提示和通知统一使用[路径格式化函数](../../ui/src/widgets/path.rs)。它将扩展长度的盘符路径和 UNC 路径转成常见的 Windows 写法，并保留盘符或网络共享名。其他命名空间保持原样，会话状态和请求仍使用原始路径。

Windows 上的 38 项定向 UI 测试全部通过。其中两项格式化测试覆盖包含 Unicode 的盘符路径、网络共享、普通路径、相对路径以及 Windows 设备和卷路径。测试使用模拟的 UI 状态，已安装桌面的实际悬停提示尚未复验。
