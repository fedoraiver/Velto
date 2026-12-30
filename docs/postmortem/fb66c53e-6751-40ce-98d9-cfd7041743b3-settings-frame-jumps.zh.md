# 切换页签时设置窗口移位或改变大小

[English](fb66c53e-6751-40ce-98d9-cfd7041743b3-settings-frame-jumps.md) | 中文

## 症状与复现

打开内容较少的设置页，拖动标题栏，再切换到较长的页面并滚动。对比每次操作前后的窗口外框和顶部导航位置。

## 原因与修复

固定居中锚点会反复设置位置，页面内容也参与了窗口尺寸计算。在 `Preferences` 中仅将初始矩形居中，限制在可用屏幕内并允许拖动。导航留在页面滚动区外，关闭两个方向的自动收缩。

## 验证与限制

模拟输入用例 `settings_pages_keep_the_navigation_and_dragged_frame_in_place` 已通过，覆盖逐页切换后的外框与导航位置。未实测系统显示缩放或跨屏切换。

源码 · [preferences.rs](../../ui/src/preferences.rs) · `b269dff`

相关案例 · [时间码边框撑满增高的传输栏](fbb47d36-171f-4e42-8c67-fe41c611dee2-timecode-stretched-frame.zh.md)

## 文件对话框和模态窗口的后续修正

用户将可拖动的要求扩展到全部 Velto 自有窗口。**打开工程**和**保存当前工程包**也使用了固定锚点。[文件对话框](../../ui/src/workbench.rs)改为仅在初次显示时居中。[模态窗口标题](../../ui/src/widgets/modal.rs)在模态层内接收拖动，移动时遮罩仍有效。即使拖动在确认按钮上结束，也必须重新点击才能执行。系统文件选择器和厂商编辑器内部控件仍由各自的窗口系统管理。

模拟输入用例 `open_project_title_drag_preserves_media_grants_and_corner_resize`、`save_current_package_title_drag_still_requires_a_separate_valid_click` 和 `modal_title_drag_keeps_the_backdrop_and_requires_a_new_restore_click` 均已通过。尚未实机验证窗口行为。
