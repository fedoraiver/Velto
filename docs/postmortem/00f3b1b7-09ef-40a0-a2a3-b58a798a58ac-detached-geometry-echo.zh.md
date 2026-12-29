# 分离面板拖动时反复向系统回发位置

[English](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.md) | 中文

## 症状与复现

拖动或缩放独立窗口会抖动。先检查移动期间发出的窗口命令，区分外框左上角和客户区尺寸。

## 原因与修复

每帧把观测到的几何值重新传给窗口构造器，会让观测变成新的定位请求。只在创建或显式恢复时设初始边界。移动时在内存中记录，稳定 200 毫秒后持久化，手动保存取最近有效位置。

## 验证与边界

模拟窗口事件用例 `native_drag_and_resize_never_echo_geometry_back_to_the_window_manager` 通过。拖动过程中应没有外框定位或客户区尺寸回发。消除回写后仍有独立的重绘开销。

核对位置 · [detached.rs](../../ui/src/detached.rs) · `8159808`

相关案例 · [分离卷帘不再回发位置却仍卡顿](2b0ac52f-ca0e-4b1c-97e4-5140a70245c1-detached-move-redraw.zh.md) · [恢复窗口后无法碰到标题栏](dfde5d57-9bdc-4450-9a42-403000873c88-unreachable-title-bar.zh.md) · [无法把 Steps 拖到 Mixer 前面](09150808-cbe5-489b-9336-c74efafe7155-tab-insertion-index.zh.md)
