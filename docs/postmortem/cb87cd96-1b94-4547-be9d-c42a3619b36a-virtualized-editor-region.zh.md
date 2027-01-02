# 将虚拟化编辑器的窗口区域限制在 Studio 视口内

[English](cb87cd96-1b94-4547-be9d-c42a3619b36a-virtualized-editor-region.md) | 中文

## 触发条件与证据

在 `e3d61cd7` [修正 VST3 DPI](fef92d5a-322a-4c0e-8c6d-18e78c335614-vst3-view-dpi.zh.md) 后，Analog Lab V 的可见控件已能响应。在 144 DPI 下，1280 × 886 的逻辑客户区占用 1920 × 1329 个物理像素。工作线程将 1872 × 1085 的物理矩形传给 `SetWindowRgn`，用 `GetWindowRgn` 和 `GetRgnBox` 回读得到 2808 × 1628。编辑器截获了 Studio 滚动条上 (1893, 615) 和 Studio 客户区下方 (1500, 1330) 的点击。

## 原因与修复

Windows 再次缩放了 96 DPI 窗口的区域。在 `12dc2e1c` 中，[定位代码](../../engine/src/plugins/host/worker/placement.rs)在工作线程和窗口各自的 DPI 上下文中测量同一个已验证的客户区。[几何计算](../../engine/src/plugins/host/worker/surface.rs)使用物理像素处理桌面原点、滚动偏移和区域交集。最后转为窗口单位时，可见区边界向内取整，[遮挡区域的孔洞](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.zh.md)向外取整。上述示例需要传入 1248 × 723 的区域。显示[直显窗口](../../engine/src/plugins/host/worker/direct.rs)前，工作线程从缩放后回读的区域中减去允许显示的物理区域。若有剩余像素，则拒绝此次定位。

[纹理输入转发](../../engine/src/plugins/host/worker/relay.rs)使用相同的尺寸换算物理像素中心，用于命中测试，也支持捕获期间带符号的位置。鼠标消息以接收子窗口的客户区原点为基准。滚轮消息保留屏幕坐标。按键事件跳过换算。工作线程在投递消息前恢复线程上下文。无法安全换算时，取消这批输入并沿用已有的 External 恢复路径。其他窗口和其他界面线程仍不能接收输入。

## 验证与局限

[直显区域测试](../../engine/src/plugins/host/worker/surface.rs)覆盖非整数边界、窄孔洞、滚动偏移、负坐标显示器原点和等比例映射。[无声转发测试](../../engine/src/plugins/host/worker/input_policy/tests.rs)覆盖子窗口选择、捕获后拖动、两个方向的滚轮和键盘焦点。定向格式与空白检查已通过。

Windows 待验项包括滚动后回读物理区域，确认滚动条、浮层和窗口外部的点都未命中编辑器，拖动可见旋钮，以及切到 External 后确认已清除区域。尚未实测 CPU 和 GPU 纹理输入或不同 DPI 显示器之间的移动。
