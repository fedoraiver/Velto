# 无法把 Steps 拖到 Mixer 前面

[English](09150808-cbe5-489b-9336-c74efafe7155-tab-insertion-index.md) | 中文

## 症状与复现

把末尾标签拖到本组开头时会追加到末尾或拆分面板。对照插入线和释放后的真实顺序。

## 原因与修复

中央合组只会追加。先判定标签矩形，再判定内容区。按标签中点确定间隙，扣除源标签移除带来的偏移，并用另一个标签作锚点。窗口内空白不能触发分离。

## 验证与边界

`steps_drops_before_mixer_without_splitting_and_moves_right_by_one_slot` 核对两个方向。布局模拟还验证了取消、重新停靠和顺序持久化，未测真实拖动反馈。

核对位置 · [layout.rs](../../ui/src/layout.rs) · `ed70966`

相关案例 · [分离面板拖动时反复向系统回发位置](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.zh.md)
