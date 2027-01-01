# 切换页签时设置窗口移位或改变大小

[English](fb66c53e-6751-40ce-98d9-cfd7041743b3-settings-frame-jumps.md) | 中文

## 症状与复现

打开内容较少的设置页，拖动标题栏，再切换到较长的页面并滚动。对比每次操作前后的窗口外框和顶部导航位置。

## 原因与修复

固定居中锚点会反复设置位置，当前选中的页面也会影响窗口大小。在 `Preferences` 中仅将初始矩形居中，限制在可用屏幕内并允许拖动。导航留在页面滚动区外，关闭两个方向的自动收缩。

## 验证与限制

模拟输入用例 `settings_pages_keep_the_navigation_and_dragged_frame_in_place` 已通过，覆盖逐页切换后的外框与导航位置。未实测系统显示缩放或跨屏切换。

源码 · [preferences.rs](../../ui/src/preferences.rs) · `b269dff`

相关案例 · [时间码边框撑满增高的传输栏](fbb47d36-171f-4e42-8c67-fe41c611dee2-timecode-stretched-frame.zh.md)

## 文件对话框和模态窗口的后续修正

用户将可拖动的要求扩展到全部 Velto 自有窗口。**打开工程**和**保存当前工程包**也使用了固定锚点。[文件对话框](../../ui/src/workbench.rs)改为仅在初次显示时居中。[模态窗口标题](../../ui/src/widgets/modal.rs)在模态层内接收拖动，移动时遮罩仍有效。即使拖动在确认按钮上结束，也必须重新点击才能执行。系统文件选择器和厂商编辑器内部控件仍由各自的窗口系统管理。

模拟输入用例 `open_project_title_drag_preserves_media_grants_and_corner_resize`、`save_current_package_title_drag_still_requires_a_separate_valid_click` 和 `modal_title_drag_keeps_the_backdrop_and_requires_a_new_restore_click` 均已通过。当前的[保存对话框测试](../../ui/src/workbench/project_open/window_drag.rs) `save_actions_title_drag_requires_separate_preview_and_confirmation_clicks` 检查拖动标题栏后是否仍需分别点击预览和确认。尚未实机验证窗口行为。

## 分组导航与返回搜索结果

**需求变更。** 设置页现在分为四组。点击结果打开详细编辑器时，如果当帧的列表提前结束，滚动位置就可能因列表变短而被截断。[导航逻辑](../../ui/src/preferences/navigation.rs)先绘完列表再打开目标。结果列表和各个页面分别保存滚动位置。窄窗口用分类选择器替换侧栏，搜索框仍然可见。

[模拟输入](../../ui/src/preferences/navigation/tests.rs)在 1220 × 840 和 540 × 490 逻辑点下验证通过，覆盖固定搜索框、返回位置、窄窗分类选择和重置确认。[另一项测试](../../ui/src/theme/hover_tests.rs)在每逻辑点对应 1、1.25、1.5 和 2 像素时比较了标题栏按钮。尚未验证原生窗口跨屏移动。
