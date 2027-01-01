# 导出尚未完成时队列和状态栏已显示 100%

[English](cbed4e6a-2103-4197-a5a4-5a0fb1d01d88-export-percentage-rounding.md) | 中文

## 触发条件与原因

处理完 1,000 帧中的 999 帧时，按最接近的整数百分比显示会得到 100%。文件很长时，将两个计数转为 `f32` 还可能在做除法前就丢失一帧的差值。即使引擎计数正确，[队列](../../ui/src/exports.rs)和[状态栏](../../ui/src/workbench.rs)也会受到影响。如果计数本身已经等于总帧数，请另查[写入器末次刷写失败](5e090841-d5ae-455b-8c9f-4048c5c9116c-export-final-flush.zh.md)的问题。

## 修复

两处界面现在都调用 `progress_percent`。该函数在做乘法前先将计数转为更宽的整数类型，再做整数除法。总帧数为零时显示 0%，未完成时最多显示 99%。队列进度条及其文字使用相同的数值。达到总帧数表示编码结束，发布结果仍要查看 `state`。

## 验证与限制

[整数回归](../../ui/src/exports.rs) `loudness_progress_never_rounds_incomplete_counts_to_full` 覆盖零值、四分之一进度、舍入临界点、用 `f32` 会丢失精度的大数和 `u64` 最大值。[无窗输入辅助函数](../../ui/src/live_tests.rs)在检查控件前清空纹理变更，做法见 [egui 输入测试在断言后中止](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)。

在 Windows 上按完整名称运行整数回归和无窗测试 `loudness_controls_only_submit_enabled_options_and_remember_disabled_values`，两项均通过。静态检查确认两处界面共用同一函数。尚未验证原生窗口、GPU 绘制和实际导出时的进度。
