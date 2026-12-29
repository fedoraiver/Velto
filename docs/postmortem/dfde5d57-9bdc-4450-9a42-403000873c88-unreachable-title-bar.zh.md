# 恢复窗口后无法碰到标题栏

[English](dfde5d57-9bdc-4450-9a42-403000873c88-unreachable-title-bar.md) | 中文

## 症状与复现

移除显示器或屏幕之间存在空隙时，标题栏可能落在所有工作区之外。副屏上的负坐标本身合法。

## 原因与修复

仅在创建或恢复窗口时检查是否有足够的标题栏可操作。无法触及时移到最近的工作区，保留客户区大小、置顶状态和系统拖动行为。

## 验证与边界

隔离 Windows 探针在 150% DPI 下找回了屏外测试窗口，未激活窗口，尺寸和置顶不变。模拟覆盖屏幕间隙和负坐标。实体拔屏和混合 DPI 拖动尚未验证。

原 Windows 修复见 `842bed0` 和 `8d6936d` 中的 `ui/src/detached/placement.rs`。从 `03a7211` 起，[detached.rs 中的 placement](../../ui/src/detached.rs) 将浮动面板限制在工作区内。

相关案例 · [分离面板拖动时反复向系统回发位置](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.zh.md)
