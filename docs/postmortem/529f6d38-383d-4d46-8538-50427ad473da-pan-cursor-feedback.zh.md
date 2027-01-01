# 平移画布时，移动指针只在松开按键时闪现

[English](529f6d38-383d-4d46-8538-50427ad473da-pan-cursor-feedback.md) | 中文

## 症状与原因

启用 Velto 指针，在画布空白处按住鼠标中键，拖到滚动边界。空心箭头变成了系统箭头。松开中键时，四向移动指针短暂闪现，随后又变回空心箭头。

为了应用最后一段位移，[导航逻辑](../../ui/src/zoom.rs)从按下到松开一直占用这次手势。[导航控件](../../ui/src/zoom/controls.rs)在此期间持续请求移动指针。[指针处理逻辑](../../ui/src/cursor.rs)在中键按住的每一帧都会取走请求并清空图像，直到松开那一帧才通过中键检查。

## 修复

按视口单独报告仍按住的平移手势，使用[当前生效的手势绑定](../../ui/src/zoom_bindings.rs)在按下时捕获的按钮。捕获有效期间，即使视图已到边界、无法继续移动，也保持移动指针，并以系统抓握图标作为回退。取消平移后仍占用该按钮，直到松开，这样可以立即恢复普通悬停，又不会重新开始拖动。其他中键操作保持原有行为。松开时，先应用最后一段位移，再判断指针位于滚动条的哪个部位。

## 检查与局限

已静态核对手势捕获、取消和最终指针输出路径。定向 Rust 格式检查、空白检查和双语文档检查均已通过。以下四项[无窗测试](../../ui/src/cursor/tests/pan.rs)均在 macOS 上通过。另一项片段拖动检查现已区分有效轨道和末轨下方的空白区域，修正后也在 macOS 上通过。系统指针合成和实体鼠标输入仍未实测。

- `captured_pan_keeps_move_at_limits_and_restores_hover_on_release` 检查主视口的指针图像和分离视口绘制的指针纹理。
- `cancelled_pan_yields_immediately_and_cannot_restart_while_held` 覆盖视图变化、失焦和指针移出窗口。
- `pan_follows_the_bound_button_and_keeps_native_fallback` 覆盖清空和重绑手势，以及启用和关闭主题指针的情况。
- `pan_release_uses_the_scrollbar_grip_under_the_final_view` 检查松开当帧的滚动条手柄命中结果。

另见[编辑区空白处出现系统指针](1f2f06d1-13ff-4d32-b853-de720fcfdcc9-cursor-client-gaps.zh.md)和[拖动分隔条时的指针反馈](f6e1a262-a237-4a9d-9186-67227208bd21-native-resize-cursor.zh.md)。
