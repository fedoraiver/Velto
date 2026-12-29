# 恢复布局后，浮动面板的标题栏仍停在旧位置

[English](1c961ee9-bd8e-4a4a-a839-9c27cafa9ad2-cached-title-position.md) | 中文

## 症状与复现

拖动浮动面板并调整大小，保持面板打开，恢复原布局。标题栏可能仍停在拖动后的位置。缩小工作区后，面板也可能超出重新计算的边界。排查时要对比 egui 实际绘制的矩形和目标矩形。

## 原因与修复

[工作室面板](../../ui/src/detached.rs)和 [Wrapper 浮窗](../../ui/src/wrapper/frame.rs)都已根据工作区调整目标矩形。`current_pos` 设置左上角后，egui 仍可能沿用可移动窗口缓存的锚点，导致尺寸正确，位置却没有更新。

`47cd8a5` 在两条路径中都用 `fixed_pos(rect.min)` 指定位置，把最小和最大尺寸都设为目标尺寸，并跳过基于旧尺寸的二次约束。只有缺少上次的几何信息，或左上角、右下角中任一点的偏差超过一个物理像素时，才在当轮强制校正。这样既能容忍像素取整误差，也允许用户在后续帧正常拖动和调整大小。

## 校验与边界

- [面板模拟用例](../../ui/src/detached/tests.rs)中的 `title_drag_and_corner_resize_survive_hide_and_explicit_layout_restore` 对比隐藏后重新显示与显式恢复布局的结果。`offscreen_panel_is_clamped_and_stays_inside_the_workspace` 检查缩小工作区后的边界和置顶状态。
- [Wrapper 模拟用例](../../ui/src/wrapper/frame/tests.rs)中的 `title_drag_corner_resize_and_live_layout_restore_preserve_the_body_id` 检查 egui 的实际矩形和内容 ID 是否保持稳定。`restored_preferences_never_open_instances_or_lose_geometry_on_small_screens` 检查工作区重新变大后能否恢复原有几何信息。

静态核对确认两条路径都已应用校正。本次记录未运行模拟用例，也未验证 Windows 实机上的显示器变更和跨 DPI 拖动。

相关问题 · [恢复窗口后无法触及标题栏](dfde5d57-9bdc-4450-9a42-403000873c88-unreachable-title-bar.zh.md)
