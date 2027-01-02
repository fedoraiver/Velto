# 让高 DPI 下的 VST3 控件与可见位置对齐

[English](fef92d5a-322a-4c0e-8c6d-18e78c335614-vst3-view-dpi.md) | 中文

## 触发条件与证据

Windows 在 144 DPI 下能打开 Analog Lab V VST3，鼠标也能命中[可见的 JUCE 子窗口](4529212c-1a57-4d32-8301-8ab311257b1e-juce-window-hit.zh.md)。在 Native 和 External 中拖动可见的 Brightness 旋钮均无反应。新实例首次保存前就能复现。在 1280 × 886 的客户区内，鼠标悬停在可见圆心 (147, 580) 时没有反馈。在 (98, 682) 处能看到数值，拖动可使其从 0.223 变为 0.391。偏移量与以客户区左下角为原点放大 1.5 倍的结果吻合。

## 原因与修复

外框和子窗口均报告 144 DPI。查询 [VST3 内容缩放接口](https://github.com/steinbergmedia/vst3_pluginterfaces/blob/4f547e8e102b47de4a8b8aaf343c73b700786372/gui/iplugviewcontentscalesupport.h)时，视图返回 `kNoInterface`。将该视图挂接到按显示器感知 DPI 的窗口后，绘制与命中测试使用了不同的单位。对照实验保持视图创建方式不变，仅在挂接期间启用 [Windows DPI 虚拟化](https://learn.microsoft.com/en-us/windows/win32/hidpi/high-dpi-improvements-for-desktop-applications)。外框和子窗口随后均报告 96 DPI，工作线程恢复原上下文后测得 1920 × 1329 个物理像素。

在 `e3d61cd7` 中，[挂接代码](../../engine/src/plugins/host/native/attachment.cpp)在隐藏外框的实际 DPI 高于 96 时执行检查。仅当查询明确返回接口不存在且指针为空时，宿主才启用 Windows 缩放。宿主先销毁临时外框，再创建替代外框，之后才把外框提供给视图。作用域结束时恢复上下文，覆盖失败、同步调整尺寸和清理路径。插件拒绝缩放或查询出错时沿用原有的[缩放协商](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.zh.md)。宿主不改动用户缩放比例、进程 DPI 或系统设置。

## 验证与局限

Windows 的五项原生构建和回归检查均通过。内存中的[编辑器测试](../../engine/src/plugins/host/native/editor_test.cpp)覆盖 96 和 144 DPI、接口错误、挂接后重试缩放、替换和挂接失败，以及调用线程上下文恢复。使用正式桥接库，在可见圆心用真实鼠标拖动，Brightness 在 Native 中从 0.223 变为 0.439，切到 External 后继续变为 0.655。返回 Native 并关闭重开后，宿主和控件位置均保留。

虚拟化后的 `PrintWindow` 图像出现黑边。应分别核验实际屏幕和各点命中的窗口。后续问题见[物理裁剪和纹理输入](cb87cd96-1b94-4547-be9d-c42a3619b36a-virtualized-editor-region.zh.md)。尚未验证不同 DPI 显示器之间的移动、缺少该接口但自行缩放的其他视图，以及位图清晰度。

### 后续独立复验发现的限制

Windows 上的 `81d200e3` 使用与 `24adf2bf` 同源码的正式桥接库。在全新隔离工程中，第 8 轨的 Analog Lab V VST3 已加载，MCP 报告 `editor_open=true`，`WindowFromPoint` 命中 JUCE。首次滚动前，用 `GetDC(NULL)` 和 `BitBlt` 从实屏采样 1800 × 1050 区域，即使加上 `CAPTUREBLT` 也只能看到 Studio 底色。此前能成功拖动旋钮的旧桥接库也复现了空白画面。新实例直接打开 External 时一片纯白。隔离试验桥的三个独立工作进程分别全程使用 PMv2 144 DPI、在 `createView` 后切换到 96 DPI、从 `createView` 开始使用 96 DPI。每次两个可见 JUCE 层的尺寸都符合预期，直接打开 External 却均为白屏。画面显示仍不稳定，现有证据无法将空白归因于 DPI、参数队列、驱动或插件内部实现。
