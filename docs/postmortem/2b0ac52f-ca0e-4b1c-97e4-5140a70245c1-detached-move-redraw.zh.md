# 分离卷帘不再回发位置却仍卡顿

[English](2b0ac52f-ca0e-4b1c-97e4-5140a70245c1-detached-move-redraw.md) | 中文

## 症状与复现

几何回写修复后用户再次报告卡顿。先沿 egui-winit 和即时子视口追踪 `Moved`，再判断是否需要修改坐标保存逻辑。

## 原因与修复

子窗每次移动请求重绘都可能让主窗重新布局整个工作区。Windows 上仅当已有刷新计划时合并纯移动事件。保留输入、DPI 变化、生命周期事件、最后正常边界和主窗隐藏时的刷新来源。

## 验证与边界

隔离 Win32 探针移动 120 次，已有刷新计划时额外重绘请求从 120 降为 0，最终位置一致。`piano_moves_share_the_main_repaint_and_keep_the_last_normal_frame` 通过。探针模拟向主窗转发，未测帧率，也未持续拖动真实 Velto 窗口。

核对位置 · [tests.rs](../../ui/src/detached/tests.rs) · `ab4dd5c`

相关案例 · [分离面板拖动时反复向系统回发位置](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.zh.md) · [密集编排滚动生成过多几何图形](9b2ddbbc-2661-457a-adb7-b4a1e106752b-dense-clip-thumbnails.zh.md)
