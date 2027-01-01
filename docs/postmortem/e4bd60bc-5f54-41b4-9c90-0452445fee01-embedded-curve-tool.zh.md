# 首次按下鼠标时确定自动化编辑工具

[English](e4bd60bc-5f54-41b4-9c90-0452445fee01-embedded-curve-tool.md) | 中文

## 需求变更

编排区现在将[自动化子轨](../../ui/src/curves/tracks.rs)放在所属轨道下方，复用完整曲线编辑器的点操作。编排区单独记住子轨工具，钢琴卷帘和曲线面板继续共用工具选择。标尺上重复的曲线和[路由](806c16f9-157a-4381-909b-e88805b3e130-short-mixer-routing.zh.md)开关已移除。

## 触发条件与修复

将编排工具设为绘制片段，自动化子轨工具设为选择点。鼠标绑定在内嵌图形建立编辑上下文之前就已分派，因此仅对曲线选择工具生效的绑定可能漏掉首次按下，松手时又识别到另一种工具。[编辑器](../../ui/src/curves/mod.rs)现在先检查 egui 对已显示图形的命中结果，再解析绑定。[子轨](../../ui/src/curves/tracks/lane.rs)为每个可见区间登记图形 ID。[轨道行布局](../../ui/src/arrangement/automation.rs)将显示位置映射回真实轨道，并排除自动化子轨上的片段命中。

## 验证

Windows 上的[首次点击测试](../../ui/src/curves/tests/arrangement_automation.rs)使用条件为 `panel == curves && tool == select && mouseTarget == automation` 的绑定，结果通过。按下和松手时均识别为选择点工具，编辑只作用于目标声像参数。[编排测试](../../ui/src/arrangement/tests/routing.rs)覆盖保留的标尺操作、子轨行与轨道重排。测试使用无头 egui。尚未验证原生指针捕获和 macOS。另见[同步后的快捷键目标](aed1d15c-e855-45f6-a742-3851f1c6ac55-automation-shortcut-target.zh.md)。
