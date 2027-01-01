# 桌面捕获鼠标时保留插件编辑器输入

[English](29873241-085d-43c0-bdc7-e630af65ca88-studio-pointer-capture.md) | 中文

## 故障与原因

内嵌编辑器看起来没有响应。录屏无法确定按下事件在哪一步丢失。在合成分派序列中，前台 Studio 窗口在工作进程读取按下事件之前已捕获鼠标。[输入策略](../../engine/src/plugins/host/worker/input_policy.rs)将其视为无关窗口并清空队列。该序列复现了输入丢失的一种情况，未必能解释各厂商插件出现的所有症状。

## 边界

[回传逻辑](../../engine/src/plugins/host/worker/relay.rs)区分已核实的来源窗口和插件目标。它不会向来源窗口派发输入或释放其捕获。焦点、进程、实例、尺寸和子窗口校验继续生效。插件子窗口接管捕获后，丢失捕获就取消手势。[纹理输入](../../ui/src/wrapper/texture.rs)在缩放预览期间取消活动手势，等待当前流的画面呈现。另见[遮挡与捕获](205477e4-d7af-421e-9b8e-707124191074-wrapper-occlusion.zh.md)。

## 验证

隔离夹具中，旧策略使 `texture_relay_studio_capture_keeps_the_gesture_on_the_pressed_child` 失败。修复后夹具 15 项全部通过。`texture_floating_controls_change_the_next_frame_at_open_zoom_and_tab_return` 在分数 DPI 下检查模拟按钮、旋钮、滚轮、松手、失焦和下一帧像素。集成版本的 13 个回传用例和 13 个纹理用例均通过。未验证实际鼠标捕获、原生子控件、输入法或用户插件。
