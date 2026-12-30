# 最大化按钮高亮却不响应单击

[English](024dfce7-06aa-4e35-ad1e-f6b354428c53-maximize-button-input.md) | 中文

## 症状与复现

打开设置，将指针移到主窗口的最大化按钮上。Windows 11 可能弹出分屏布局，按钮看起来已高亮，单击后窗口却没有变化。设置是主视口内的 egui 浮窗。

## 原因与修复

原设计要求悬停时支持系统分屏，新需求改为只高亮。单击失效的原因是自绘按钮返回了 `HTMAXBUTTON`，指针输入由系统非客户区接收，而 egui 在等待客户区的按下与释放。单独检测悬停能画出高亮，却无法补齐点击事件。

让按钮留在 `HTCLIENT` 内。用同一份 egui 响应处理高亮及最大化或还原命令。原生命中测试只处理缩放边缘。隐藏窗框后若缩放钩子安装失败，从客户区边缘发起缩放拖动。若无法确认系统窗框已隐藏，标题栏由系统接管，避免重复绘制按钮。

## 验证与限制

使用[标题栏测试](../../ui/src/titlebar/tests.rs)中的 `settings_stays_open_while_maximize_highlights_and_toggles_once_on_release` 和 `native_frame_keeps_settings_and_title_without_duplicate_caption_controls`，再用[窗框测试](../../ui/src/window_frame/tests.rs)检查两种回退和 DPI 变化。标题栏与窗框的定向模拟已通过。模拟无法确定用户当时实际使用的窗框。系统标题栏仍可能显示分屏布局。Windows 11、多屏混合 DPI 和实际点击需另行验证。

源码 · [标题栏](../../ui/src/titlebar.rs) · [Windows 命中测试](../../ui/src/window_frame/windows.rs)
