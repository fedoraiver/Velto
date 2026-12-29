# 收起检查器后无法得知宿主故障

[English](3c22084d-8299-4287-9946-d58bb4def2d0-missed-worker-failure.md) | 中文

## 症状与复现

一次开窗任务成功后就结束，之后的故障通知却依赖一个可能隐藏的面板。

## 原因与修复

有启用设备且队列空闲时，在面板之外低频读取宿主元数据。核对回复修订号，按实例和代次去重，给出重新加载入口。观察状态不能触发自动重启。

## 验证与边界

`worker_failures_are_reported_once_per_generation_without_the_inspector` 验证抑制相同故障行、下一代次重新提示。用模拟故障状态完成，未让真实进程崩溃。

核对位置 · [tests.rs](../../ui/src/plugin_launch/tests.rs) · `9903ead`

相关案例 · [乐器宿主崩溃后回退到内置音色](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.zh.md) · [把编辑器忙误报成不支持原生界面](8425004e-ce1d-4944-ac5a-c48b7f375f2e-editor-busy-error.zh.md)
