# Wrapper 打开时的客户区尺寸不正确

[English](849dd341-9616-4ee2-840d-37d14e6305a9-wrapper-client-size.md) | 中文

## 症状与复现

在浮动 Wrapper 中打开固定尺寸的编辑器，调整 Wrapper 的大小后重新打开编辑器，再换一个显示缩放比例重复操作。保存的矩形过小时可能截断控件，过大时可能留下空白。排查时需分别测量客户区、标题栏、工具栏和窗框。

## 原因与修复

桌面端使用已保存的矩形或默认的 640 × 440 逻辑点矩形。桌面端还不知道编辑器实际大小时，工作进程就把可见区域当成了调整尺寸的请求。状态回包中没有客户区尺寸。视图被裁剪后，用户无法滚动至底边或右边。

[工作进程](../../engine/src/plugins/host/worker/placement.rs)在裁剪前用 `GetClientRect` 测量当前客户区。[协议](../../protocol/src/editor_surface.rs)分别表示完整尺寸、可见矩形和滚动偏移。[会话](../../engine/src/session/plugin_editor.rs)为匹配的实例和代次返回 `editor_metrics`。[桌面端缓存](../../ui/src/plugins/hosts.rs)在更新记录前核对修订号与代次。

每次打开时，[浮窗](../../ui/src/wrapper/frame.rs)将客户区从像素换算为逻辑点一次，再加上窗框边距、标题栏和实测的控件高度。工具栏换行、原生尺寸或 DPI 变化后会重新测量。用户仍能手动调整窗口大小，停靠页的共享尺寸保持不变。空间不足时，[视口](../../ui/src/wrapper/native.rs)会为滚动条留出位置。原来的[定位计算](../../engine/src/plugins/host/worker/surface.rs)会平移完整的弹出窗口，并将绘制和指针命中都限制在可见区域内。自 `8b848e83` 起，桌面端改为[用纹理绘制编辑器](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.zh.md)。

## 校验与边界

- [窗框模拟用例](../../ui/src/wrapper/frame/tests.rs)覆盖重新打开、DPI、工具栏换行、手动调整大小和较小的工作区。[视口模拟用例](../../ui/src/wrapper/native.rs)检查两个方向的滚动偏移和滚动条所需的空间。
- [工作进程模拟用例](../../engine/src/plugins/host/worker/surface.rs) · `scrolling_moves_the_full_popup_and_clips_in_client_pixels` 检查了显示器坐标为负数的情况，以及客户区缩小后失效的偏移量。[IPC 模拟用例](../../engine/src/plugins/host/ipc/tests.rs)检查测量数据仅来自已获准且打开的视图。

静态核对追踪了客户区尺寸从工作进程到浮窗的传递路径。定向格式和空白检查通过。联编后的窗框、视口、工作进程和 IPC 模拟均已通过。此次尚未验证真实 Windows 窗口尺寸、指针命中及跨显示器变化。

## 首次布局的需求变更

桌面端应立即反馈本机开窗请求，即使新设备尚未获得实例 ID。以前，视口可能在测得尺寸前就注册全部可用空间。工作进程可能先收到这个临时矩形，等实际尺寸到达后又要移动窗口。

在 `257c4007` 中，[启动队列](../../ui/src/plugin_launch.rs)用本机票号跟踪加载小窗。添加或替换成功的回复提供实例 ID。下一份快照必须匹配工程和设备，编辑器状态也必须匹配宿主代次。手动开窗共用这一流程。关闭加载小窗会取消开窗，保留工程编辑。放置成功后，重试从检查宿主开始。撤销、替换、切换工程或断线后，迟到的回复不得打开另一台设备的编辑器。

保留小窗，直到编辑器已打开、定位不再处于待处理状态，且已取得有效的 `editor_metrics`。如果用户正在拖动或点击关闭，先处理完该操作。在 `7b699fe0` 中，`Frames::open_from` 用小窗最后的矩形确定浮动 Wrapper 的中心。在目标宽度下测量控件，不注册原生显示区域。将目标矩形限制在工作区内，用约 200 毫秒展开。关闭界面动效时跳过插值。停靠页保持共用尺寸。只有最终布局才能提供可见的定位区域。

静态核对[启动测试](../../ui/src/plugin_launch/tests.rs)，确认 `tests/loading.rs` 中有 `both_entry_points_wait_for_the_exact_measured_client_and_cancel_before_handoff` 和 `failed_or_expired_editor_retries_only_the_same_live_generation`。窗框测试包括 `wrapper_sizing_expands_from_the_moved_placeholder_without_intermediate_slots`，以及关闭动效、停靠和无效尺寸等用例。更新后的测试在集成后通过，未测量真实编辑器的首次显示。

相关问题 · [原生编辑器在内嵌前闪现独立窗口](cde6e24a-ae3b-45dc-980b-93a436c1100d-embedded-editor-first-show.zh.md) · [从参数切回内嵌时 Wrapper 短暂出现空白](2540b656-ff07-4994-827b-687a586b82b0-wrapper-body-switch.zh.md) · [原生编辑器无法跟随 Wrapper 独立缩放](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.zh.md) · [恢复布局后浮动面板的标题栏仍在旧位置](1c961ee9-bd8e-4a4a-a839-9c27cafa9ad2-cached-title-position.zh.md)

## 纹理视图中的小数 DPI

[外框测量](../../ui/src/wrapper/frame/sizing.rs)在计算窗口尺寸时为舍入留出 1.5 个像素的余量。若将这部分余量计入图像，原本一比一的客户区就会被拉伸，滚动时命中位置也会偏移。缩放为 175% 时，57 像素换算成逻辑点再转回来可能略大于 57。再次向上取整就会多裁一列。

只在外窗中保留余量，图像使用实际客户区尺寸。[定位](../../ui/src/wrapper/geometry.rs)和[指针映射](../../ui/src/wrapper/texture.rs)使用相同的像素边界。[小数 DPI 测试](../../ui/src/wrapper/geometry/tests.rs)及[滚动与缩放测试](../../ui/src/wrapper/texture/tests.rs)已通过模拟输入验证。混合 DPI 显示器之间的实际绘制仍未验证。
