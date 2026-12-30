# Windows 工程路径显示了扩展长度前缀

[English](63c8e0fc-302f-4878-a537-3065d3e7b453-windows-path-display.md) | 中文

## 症状与根因

鼠标悬停在已打开的 Sketch 工程标题上时，提示中的盘符前出现了 Windows 扩展长度路径前缀。会话列表和其他面板也可能显示此前缀。在 Windows 上，[Manager](../../manager/src/manager.rs) 和[工程包工作区](../../engine/src/package_workspace.rs) 规范化路径时可能返回这种格式。[标题栏](../../ui/src/titlebar.rs)和[会话列表](../../ui/src/sessions/manager.rs)直接显示了返回的字符串。

## 修正与验证

显示已解析路径的标签、悬停提示和通知统一使用[路径格式化函数](../../ui/src/widgets/path.rs)。它将扩展长度的盘符路径和 UNC 路径转成常见的 Windows 写法，并保留盘符或网络共享名。其他命名空间保持原样，会话状态和请求仍使用原始路径。

Windows 上的 38 项定向 UI 测试全部通过。其中两项格式化测试覆盖包含 Unicode 的盘符路径、网络共享、普通路径、相对路径以及 Windows 设备和卷路径。测试使用模拟的 UI 状态，已安装桌面的实际悬停提示尚未复验。

## 后续排查插件提示、消息和可编辑路径

[插件选择器](../../ui/src/plugins/placement/picker.rs)和[浏览器](../../ui/src/panels/plugin_browser.rs)仍将原始模块路径拼进多行提示，禁用时也会显示。失败模块列表、导出完成通知、备份恢复和曲线导出也可能暴露同一前缀。普通字符串既可用来识别对象，也可直接显示。输入框直接绑定该字符串就会显示原始写法，若每帧改写字符串，又会悄悄改变下一次请求。

[UiPath](../../ui/src/widgets/path.rs) 默认格式化单条路径。身份比较和文件操作使用原值。共用路径输入框编辑可见文本，保留未修改的值，包括未改动的素材授权目录。拼接消息前逐个格式化路径。[插件目录诊断](../../ui/src/plugins/folders.rs)只解析[引擎](../../engine/src/plugins/folders.rs)中两种已知的错误格式。普通文本、源文和 JSON 均保留原样。

[CI 检查](../../tools/check_ui_paths.py)在原代码中检出了插件选择器、浏览器、失败模块列表、导出通知、恢复提示和曲线传输中绕过格式化的写法。修改后的 GUI 通过了检查，检查器的[正反例](../../tools/test_ui_paths.py)也已通过。语法检查可追踪常用名称和局部别名，无法推断任意字符串中是否包含路径。

`ui_path_` 模拟测试覆盖[启用与禁用悬停](../../ui/src/plugins/placement/tests.rs)、[选择最近工程](../../ui/src/start_page/page.rs)、[备份恢复](../../ui/src/workbench/project_open/window_drag.rs)、[素材目录授权](../../ui/src/workbench/project_open.rs)和[消息历史与气泡](../../ui/src/notifications/tests.rs)。新增 Rust 模拟已在 Windows 上通过，路径检查器未报告违规。未目视复验已安装桌面的实际显示。
