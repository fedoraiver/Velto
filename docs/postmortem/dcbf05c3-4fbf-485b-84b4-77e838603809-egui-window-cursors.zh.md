# 数值框和浮窗未显示对应手势的主题指针

[English](dcbf05c3-4fbf-485b-84b4-77e838603809-egui-window-cursors.md) | 中文

## 症状与原因

将指针悬停在达到上限或下限的可拖动数值框、停靠的 Wrapper 边界或浮窗的边角上。egui 会为这些控件请求系统缩放图标。指针处理逻辑保留了所有此类请求，包括来自 Velto 自有控件的请求。拖动浮窗时也可能一直显示选择箭头，因为 egui 移动窗口时没有请求移动图标。

## 修复

在 [cursor.rs](../../ui/src/cursor.rs) 中，仅当指针悬停在 egui 拖动目标上或已被该目标捕获时，才为缩放图标应用主题。调宽用拉伸图案，调高用力度图案。角点按方向将[拉伸图案的线条和热点一起旋转](../../ui/src/cursor/glyph.rs) 45 度，分别缓存各个方向。关闭主题指针时保留原系统图标。

拖动 egui 标题时使用移动图案。升级 egui 时需复核 `__title_click` 响应 ID。[Wrapper 外框](../../ui/src/wrapper/frame.rs) 使用无原生标题栏的 egui 窗口，因此通过窗口区域的拖动响应识别移动。内容区有单独的拖动目标。

## 验证与限制

静态核对 egui 0.36.2 源码，确认了图标和捕获路径。定向格式与空白检查已通过。以下内存模拟用例已添加，本次未运行。原生窗框、厂商编辑器和系统指针合成仍未实测。

- [指针测试](../../ui/src/cursor/tests.rs) 包含 `drag_value_uses_stretch_at_limits_and_during_capture`、`floating_window_title_and_edges_use_distinct_theme_shapes` 和 `diagonal_stretch_rotates_custom_lines_and_hotspots_before_caching`。
- [Wrapper 测试](../../ui/src/wrapper/frame/tests.rs) 包含 `wrapper_move_corners_and_docks_use_themed_cursors`。

相关案例包括[混音台推子和分隔线](f6e1a262-a237-4a9d-9186-67227208bd21-native-resize-cursor.zh.md)以及[接线拖动目标](7f8d3588-854a-4ab9-ad1b-06c96174eae7-routing-drag-cursors.zh.md)。
