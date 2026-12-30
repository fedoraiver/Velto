# Wrapper 打开时的客户区尺寸不正确

[English](849dd341-9616-4ee2-840d-37d14e6305a9-wrapper-client-size.md) | 中文

## 症状与复现

在浮动 Wrapper 中打开固定尺寸的编辑器，调整 Wrapper 的大小后重新打开编辑器，再换一个显示缩放比例重复操作。保存的矩形过小时可能截断控件，过大时可能留下空白。排查时需分别测量客户区、标题栏、工具栏和窗框。

## 原因与修复

桌面端使用已保存的矩形或默认的 640 × 440 逻辑点矩形。桌面端还不知道编辑器实际大小时，工作进程就把可见区域当成了调整尺寸的请求。状态回包中没有客户区尺寸。视图被裁剪后，用户无法看到下方或右侧的内容。

[工作进程](../../engine/src/plugins/host/worker/placement.rs)在裁剪前用 `GetClientRect` 测量当前客户区。[协议](../../protocol/src/editor_surface.rs)分别表示完整尺寸、可见矩形和滚动偏移。[会话](../../engine/src/session/plugin_editor.rs)为匹配的实例和代次返回 `editor_metrics`。[桌面端缓存](../../ui/src/plugins/hosts.rs)在更新记录前核对修订号与代次。

每次打开时，[浮窗](../../ui/src/wrapper/frame.rs)将客户区从像素换算为逻辑点一次，再加上窗框边距、标题栏和实测的控件高度。工具栏换行、原生尺寸或 DPI 变化后会重新测量。用户仍能手动调整窗口大小，停靠页的共享尺寸保持不变。空间不足时，[视口](../../ui/src/wrapper/native.rs)会为滚动条留出位置。[定位计算](../../engine/src/plugins/host/worker/surface.rs)会平移完整的弹出窗口，并将绘制和指针命中都限制在可见区域内。

## 校验与边界

- [窗框模拟用例](../../ui/src/wrapper/frame/tests.rs)覆盖重新打开、DPI、工具栏换行、手动调整大小和较小的工作区。[视口模拟用例](../../ui/src/wrapper/native.rs)检查两个方向的滚动偏移和滚动条所需的空间。
- [工作进程模拟用例](../../engine/src/plugins/host/worker/surface.rs) · `scrolling_moves_the_full_popup_and_clips_in_client_pixels` 检查负坐标显示器以及客户区缩小后过期的偏移。[IPC 模拟用例](../../engine/src/plugins/host/ipc/tests.rs)检查测量数据仅来自已获准且打开的视图。

静态核对追踪了客户区尺寸从工作进程到浮窗的传递路径。定向格式和空白检查通过。联编后的窗框、视口、工作进程和 IPC 模拟均已通过。此次尚未验证真实 Windows 窗口尺寸、指针命中及跨显示器变化。

相关问题 · [原生编辑器无法跟随 Wrapper 独立缩放](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.zh.md) · [恢复布局后浮动面板的标题栏仍在旧位置](1c961ee9-bd8e-4a4a-a839-9c27cafa9ad2-cached-title-position.zh.md)
