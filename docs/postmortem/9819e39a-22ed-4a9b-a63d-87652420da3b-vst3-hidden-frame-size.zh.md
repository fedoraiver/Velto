# Windows 在挂接期间限制了 VST3 编辑器隐藏窗口的尺寸

[English](9819e39a-22ed-4a9b-a63d-87652420da3b-vst3-hidden-frame-size.md) | 中文

## 触发条件和原因

[修复辅助输入问题](93ddf5a2-8148-4d9b-8e02-16bf8978623f-vst3-auxiliary-only-inputs.zh.md)后，Surge XT 在 Windows 上成功加载。打开编辑器仍报错 `the worker could not size the hidden frame after attachment`。在 144 DPI 下，视图请求的客户区为 3423 × 2133 像素。加上边框和标题栏，[桥接库](../../engine/src/plugins/host/native/editor.cpp)请求的窗口外框为 3445 × 2189 像素。

日志显示，窗口跟踪尺寸上限为 3866 × 2186 像素。调用 `SetWindowPos` 时，[Windows 会检查请求的窗口尺寸](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-windowposchanging)。调用成功，但外框高度被限制在 2186 像素。挂接前后测得的客户区均为 3423 × 2130 像素。高度少了 3 像素，导致尺寸一致性检查失败。

## 仅为本次请求调整窗口上限

桥接库调用调整尺寸的函数期间，[窗口](../../engine/src/plugins/host/native/frame_size.h)在处理 [WM_GETMINMAXINFO](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-getminmaxinfo) 时，仅将上限不足的方向提高到请求的外框尺寸。函数返回后恢复原上限。最小尺寸、常规窗口调整、隐藏打开、[客户区各方向 1 至 16384 像素的限制](../../engine/src/plugins/host/native/attachment.cpp)、窗口归属和客户区尺寸一致性检查均保持不变。

## 验证和限制

Windows 日志中的 4 次尝试均遇到了同一高度上限。[隐藏窗口回归测试](../../engine/src/plugins/host/native/editor_frame_test.cpp)显式设置该上限，检查常规调整时高度受限、客户区恢复全部 3 像素、宽度超限和再次常规调整时恢复原限制。[挂接测试](../../engine/src/plugins/host/native/editor_test.cpp)使用模拟窗口覆盖失败和清理流程。

使用 `6b370eee` 的 Windows x64 Release 桥接库时，`velto_editor_frame_test`、`velto_editor_test` 和 `velto_vst3_bus_plan_test` 的退出码均为 0。Surge XT 的 VST3 编辑器成功打开。MCP 回读到完整的 3423 × 2133 像素客户区、`dpi=144` 和 `editor_open=true`。10 秒后复核时，宿主仍正常运行。本次未验证更长的会话或其他显示缩放比例。挂接后的尺寸问题见 [Wrapper 打开时的客户区尺寸不正确](849dd341-9616-4ee2-840d-37d14e6305a9-wrapper-client-size.zh.md)。
