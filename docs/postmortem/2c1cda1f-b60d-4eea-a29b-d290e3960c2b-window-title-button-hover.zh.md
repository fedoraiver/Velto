# 浮窗标题栏按钮缺少悬停高亮

[English](2c1cda1f-b60d-4eea-a29b-d290e3960c2b-window-title-button-hover.md) | 中文

## 现象与原因

在[消息浮窗](../../ui/src/notifications.rs)中，把指针移到折叠三角或关闭按钮上，图标看起来仍处于空闲状态。点击按钮仍然有效。[主题](../../ui/src/theme/style.rs)为悬停和按下设置了不同的背景色，当前景色仍清晰可读时会保留原色，图标扩张量则为零。[egui 0.36.2](../../ui/Cargo.toml) 的 `paint_default_icon` 绘制三角形，`close_button` 绘制两条线。两者都不绘制背景。

## 修复

[标题按钮绘制逻辑](../../ui/src/theme/window_title.rs)读取指针所在最上层的按钮悬停响应，在同一绘制列表中给原有图标加上背景，保留三角形的旋转动画。焦点、点击和标题栏拖动仍由 egui 处理。三角形使用主题的悬停色和按下色。叉号沿用[红色关闭按钮配色](../../ui/src/theme/hover.rs)，与[设置和分离面板](../../ui/src/detached/window.rs)一致。

升级 egui 时，应检查按钮矩形是否仍与 `__title_click` 的边缘相接，图标形状是否仍匹配。[窗口光标逻辑](dcbf05c3-4fbf-485b-84b4-77e838603809-egui-window-cursors.zh.md)也依赖这个标题栏响应。

## 验证

源码检查确认有七处使用原生关闭按钮，其中三处带折叠三角，另有两处使用 Velto 自绘关闭按钮。定向格式和空白检查通过。[window_title_buttons 测试](../../ui/src/theme/hover_tests.rs)覆盖指针移入和移出各按钮、仅悬停不触发操作、单击、拖动、键盘焦点、窗口失焦、禁用和弹出菜单遮挡。两项内存模拟均已在集成后通过。尚未验证原生显示缩放和实际视觉效果。
