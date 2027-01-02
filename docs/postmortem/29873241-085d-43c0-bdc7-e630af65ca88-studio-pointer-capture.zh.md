# 桌面捕获鼠标时保留插件编辑器输入

[English](29873241-085d-43c0-bdc7-e630af65ca88-studio-pointer-capture.md) | 中文

## 故障与原因

内嵌编辑器看起来没有响应。录屏无法确定按下事件在哪一步丢失。在合成分派序列中，前台 Studio 窗口在工作进程读取按下事件之前已捕获鼠标。[输入策略](../../engine/src/plugins/host/worker/input_policy.rs)将其视为无关窗口并清空队列。该序列复现了输入丢失的一种情况，未必能解释各厂商插件出现的所有症状。

## 边界

[回传逻辑](../../engine/src/plugins/host/worker/relay.rs)区分已核实的来源窗口和插件目标。它不会向来源窗口派发输入或释放其捕获。焦点、进程、实例、尺寸和子窗口校验继续生效。插件子窗口接管捕获后，丢失捕获就取消手势。[纹理输入](../../ui/src/wrapper/texture.rs)在缩放预览期间取消活动手势，等待当前流的画面呈现。另见[遮挡与捕获](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.zh.md)。

## 验证

隔离夹具中，旧策略使 `texture_relay_studio_capture_keeps_the_gesture_on_the_pressed_child` 失败。修复后夹具 15 项全部通过。`texture_floating_controls_change_the_next_frame_at_open_zoom_and_tab_return` 在分数 DPI 下检查模拟按钮、旋钮、滚轮、松手、失焦和下一帧像素。集成版本的 13 个回传用例和 13 个纹理用例均通过。最初这轮测试未验证实际鼠标捕获、原生子控件、输入法或用户插件。

## 按下后子窗口接管捕获

在 Windows 上实测 `a1cf89c4` 时，Ample Guitar M 的 VST3 编辑器显示的是 CPU 帧。拖动 PAN 后数值仍为 0，齿轮也没有反应。记录到的三次按下均以 `WM_LBUTTONDOWN` 送达子窗口，桌面端邮箱却没有收到对应的松开事件。物理按住 900 毫秒期间，对 Studio 线程调用 `GetGUIThreadInfo` 发现，第 24 毫秒由工作进程的子窗口捕获鼠标，第 47 毫秒已无窗口捕获。Studio 始终持有焦点并处于前台。CPU 序号保持为 1。[共享纹理发布判断错误](e6a25383-579b-4489-861f-ec8234019981-shared-texture-input.zh.md)无法解释这次记录。

[定位代码](../../engine/src/plugins/host/worker/placement.rs)将 Studio 设为了隐藏框架窗口的 Win32 所有者。[跨线程的窗口所有权会关联输入队列](https://devblogs.microsoft.com/oldnewthing/20130412-00/?p=4683)。转发按下消息时，子窗口在同步回调中请求捕获，可能接管 Studio 的鼠标捕获。允许投递前由 Studio 捕获鼠标，并不能保护回调之后的捕获状态。

嵌入期间让隐藏的框架窗口保持无所有者，并使用不激活的工具窗口样式。独立复核 Studio 原始句柄、进程、类名、标题和前台状态。窗口新增所有者、失去遮蔽、流失效或子窗口不属于该编辑器，都要拒绝投递。切换到外部窗口时，先还原扩展样式，再应用保存的位置并显示窗口。[桌面断连](../../engine/src/plugins/host/placement.rs)时，即使标签页已隐藏，也会请求还原。[宿主退出](../../engine/src/plugins/host/worker/rack.rs)时，先取消输入，再由实例销毁各自的窗口。

[窗口定位测试](../../engine/src/plugins/host/worker/surface.rs) `editor_surface_capture_source_must_remain_unowned_and_out_of_the_shell` 检查扩展样式，并检查采集窗口必须没有所有者。[转发测试](../../engine/src/plugins/host/worker/input_policy/tests.rs) `texture_relay_child_capture_spans_pumps_only_while_queues_are_isolated` 模拟子窗口在按下时捕获鼠标、跨多轮消息循环拖动、松开，以及所有权变化时取消手势。

在 Windows 的 `3d75f746` 版本上，两个测试目标均通过 `test --no-run` 编译。259 项测试全部通过，包括上述子窗口捕获测试和 `direct_region_tracks_scroll_negative_monitor_and_clipped_menu_edges`。

隔离输入队列后，另行使用 Ample Guitar M VST2 在实机上复测 CPU 路径。Studio 一直持有鼠标捕获，直到物理松开。工作进程的子窗口收到了 `WM_LBUTTONDOWN`、`WM_MOUSEMOVE` 和 `WM_LBUTTONUP`，并释放了自己的捕获。拖动期间光标偏差为（−199，14）像素，PAN 仍为 0。采集线程心跳正常，但三秒健康检查触发独立窗口恢复时，仍只发布过一帧。手动调整窗口位置的对照实验见 [JUCE 命中与窗口顺序](4529212c-1a57-4d32-8301-8ab311257b1e-juce-window-hit.zh.md)。集成版本的自动 Z 序调整、断连和退出仍待实机验证。
