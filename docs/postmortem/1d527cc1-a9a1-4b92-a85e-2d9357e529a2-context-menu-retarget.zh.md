# 切换目标后保持右键菜单打开

[English](1d527cc1-a9a1-4b92-a85e-2d9357e529a2-context-menu-retarget.md) | 中文

## 现象与原因

在空白轨道区域打开含有**添加片段**的菜单，再右击编排标尺的第 12 小节，标尺菜单只显示一帧就消失了。网格和标尺共用同一个响应 ID。由于上一帧弹窗已打开，egui 0.36.2 默认的 `CloseOnClick` 策略会把移动菜单的那次点击也当成关闭操作。钢琴卷帘同样复用了弹窗。停靠标签还有一个问题。按布局树顺序查找时，可能先找到旧菜单所属的标签，漏掉刚刚右击的标签。

## 修复

[时间线输入处理](../../ui/src/arrangement/timeline.rs)检查按下位置、取消状态和工程修订。[编排](../../ui/src/arrangement.rs)和[钢琴卷帘](../../ui/src/arrangement/piano.rs)先处理鼠标绑定，再决定是否显示菜单。[共用弹窗函数](../../ui/src/widgets.rs)仅在接受有效右击的那一帧使用 `IgnoreClicks`，下一帧恢复正常关闭行为。[标签菜单](../../ui/src/layout/preview.rs)优先选取刚刚右击的标签。

## 验证

在 Windows 上用无头 egui 模拟输入，9 项 `popup_retarget` 回归和 57 项相关检查全部通过。[画布测试](../../ui/src/arrangement/tests/mouse_bindings/popup_retarget.rs)检查松手当帧和下一帧，在网格与标尺之间双向切换，确认只对最终目标发出一次命令。测试还覆盖重复右击、菜单遮挡、鼠标绑定、Esc、点击菜单外部和修订过期。[标签测试](../../ui/src/layout/preview_tests.rs)沿布局树两个方向切换，确认只最大化最后一个标签一次，并验证失焦取消。尚未验证实体鼠标输入和 macOS。
