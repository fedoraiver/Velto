# 分离面板拖动时反复向系统回发位置

[English](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.md) | 中文

## 症状与复现

拖动或缩放独立窗口会抖动。先检查移动期间发出的窗口命令，区分外框左上角和客户区尺寸。

## 原因与修复

每帧构建窗口时，构造器都会把面板的实测位置和大小当作新的移动或缩放请求。只在创建或明确恢复窗口时设置初始边界。将当前测量值保存在内存中，稳定 200 毫秒后再写入磁盘。用户手动保存时，采用最近一帧的有效数据。

## 验证与边界

模拟窗口事件的测试 `native_drag_and_resize_never_echo_geometry_back_to_the_window_manager` 通过。它检查拖动时是否重复发送外框定位或客户区尺寸命令。停止回写后，重绘仍有额外开销。自 `03a7211` 起，分离的面板改在工作室视口内浮动。

核对位置 · [detached.rs](../../ui/src/detached.rs) · `8159808`

相关案例 · [分离卷帘不再回发位置却仍卡顿](2b0ac52f-ca0e-4b1c-97e4-5140a70245c1-detached-move-redraw.zh.md) · [恢复窗口后无法碰到标题栏](dfde5d57-9bdc-4450-9a42-403000873c88-unreachable-title-bar.zh.md) · [无法把 Steps 拖到 Mixer 前面](09150808-cbe5-489b-9336-c74efafe7155-tab-insertion-index.zh.md)
