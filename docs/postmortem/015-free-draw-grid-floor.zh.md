# 015 · 自由绘制仍受网格最短时长限制

[English](015-free-draw-grid-floor.md) | 中文

## 症状与复现

临时绕过吸附后，短拖动仍至少占一格。在不同缩放和网格下比较相同起止点。

## 原因与修复

显示分格同时被当成最短编辑时长。按模式处理拖动两端，单击默认长度单独保存，时长只受正值和工程范围约束。

## 验证与边界

`draw_uses_both_endpoints_and_clamps_only_to_available_time` 核对时长下限。相对模式保留原偏移，磁性模式取决于屏幕距离。这里检查时间计算，未测实体鼠标精度。

核对位置 · [time_snap.rs](../../protocol/src/time_snap.rs) · `e793f72`

相关案例 · [015](015-free-draw-grid-floor.zh.md)
