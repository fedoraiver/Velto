# 插件窗口的标题栏是灰色，设置窗口的标题栏却是蓝色

[English](eec6b4da-b7ce-49d4-aa52-4269a417b17c-window-title-fill.md) | 中文

## 需求与原因

**Analog Lab V · Track 7** 上方的标题栏应与设置窗口一致，其他窗口获得焦点后也应保持原色。插件绘制下方的编辑器，Velto 负责绘制标题栏。

egui 为活动窗口的标题栏使用主题中控件打开时的填充色。非活动窗口原先使用窗框背景色。[插件容器](../../ui/src/wrapper/frame/chrome.rs)和[加载窗](../../ui/src/wrapper/loading.rs)使用弱背景色，[确认对话框](../../ui/src/widgets/modal.rs)则直接在对话框背景上绘制标题。

## 修复

[普通窗口](../../ui/src/detached/window.rs)显式设置标题栏填充色。[公用绘制函数](../../ui/src/widgets.rs)为自定义标题栏使用同一个 `widgets.open.weak_bg_fill`，从加载窗过渡到编辑器的动画也沿用此颜色。默认的蓝色来自[主题](../../ui/src/theme/style.rs)，更换配色后标题栏随之变化。窗口完全折叠后，标题栏下方才使用圆角。

[UVR6 分轨窗口](../../ui/src/media/separation.rs)曾单独创建窗口，禁用折叠，也绕过了非活动窗口的标题栏配色。它现在使用公用标题栏，保留原窗口标识和请求处理。检查窗口覆盖范围时，逐个核对窗口的创建位置。[分轨窗口测试](../../ui/src/media/separation/tests.rs)让另一个窗口保持在前台，检查折叠、还原和关闭表单时是否发出请求。

## 验证

[主题测试](../../ui/src/theme/hover_tests.rs)同时检查两个窗口。[恢复对话框测试](../../ui/src/draft_recovery/tests.rs)和[插件容器测试](../../ui/src/wrapper/frame/tests/fold.rs)核对折叠后的实际绘制颜色。这些检查使用 egui 绘制图形和模拟输入，未采集实体屏幕画面，也未运行第三方编辑器。

相关问题 · [插件浮窗折叠后仍占用原来的宽度](1e6cc819-1071-404e-b71d-a2d2d06acc83-folded-wrapper-width.zh.md)
