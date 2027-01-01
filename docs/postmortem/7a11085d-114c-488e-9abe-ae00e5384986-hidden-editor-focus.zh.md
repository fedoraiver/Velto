# 再次聚焦后，隐藏的编辑器仍不可见

[English](7a11085d-114c-488e-9abe-ae00e5384986-hidden-editor-focus.md) | 中文

## 症状与复现

打开原生编辑器，将 Wrapper 切换到参数视图或选中其他停靠标签页，再次双击原设备。宿主可能报告编辑器已打开，用户却依然看不到原生窗口。如果弹出菜单恰好在聚焦前遮住目标区域，也可能触发同样的时序问题。

## 原因与修复

[启动队列](../../ui/src/plugin_launch.rs)仅凭 `editor_open` 就发送聚焦命令。只有 [Wrapper](../../ui/src/wrapper.rs) 会跟踪当前选中的标签页，并检查这一帧是否有可见的目标区域。

`67cdf4f` 在核对当前宿主代次后，将已打开编辑器的聚焦请求交给 `Wrapper::focus`。重新选中原标签页，保留标题并退出参数视图。请求将编辑器放到可见区域，若此前定位失败，则请求恢复独立窗口。定位请求收到回执后，还要等待后续状态确认定位完成，再次对照已应用的修订号、显示区域与当前目标。若此时弹出菜单遮住编辑器，就继续等到目标可见。最终只发送一次动作是 `focus` 的 `control_plugin_editor`。关闭 Wrapper 时取消尚未完成的启动请求。

## 校验与边界

- [启动模拟用例](../../ui/src/plugin_launch/tests.rs)中的 `double_click_hands_focus_to_the_wrapper_once_with_auto_start_off` 和 `wrapper_dismissal_cancels_a_late_focus_before_it_can_raise_the_tab` 检查聚焦请求只移交一次，以及取消后迟到的回复不会重新激活标签页。
- [Wrapper 模拟用例](../../ui/src/wrapper/tests.rs)中的 `focus_waits_for_a_visible_confirmed_surface_and_keeps_the_original_title` 检查重复操作、临时遮挡和标题保留。`reactivation_selects_the_original_docked_tab` 检查选中的标签页。

静态核对确认 `View::can_focus` 会在发送命令前检查当前目标。本次记录未运行模拟用例，也未验证 Windows 实机上的前台窗口激活和真实插件内部的键盘焦点。

相关问题 · [关闭或解绑失败后，编辑器失去了 Wrapper 标签页](4c5ced6d-881a-4a73-a9ea-7ebe7bfd1729-wrapper-dismissal.zh.md) · [原生编辑器无法跟随 Wrapper 独立缩放](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.zh.md)
