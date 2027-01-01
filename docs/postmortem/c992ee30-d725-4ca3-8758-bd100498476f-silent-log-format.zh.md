# 离线报告拒绝当前混音台日志

[English](c992ee30-d725-4ca3-8758-bd100498476f-silent-log-format.md) | 中文

## 现象与原因

[混音台测试](../../ui/src/panels/mixer/tests/arranged_cables.rs)在点击和按下两项耗时后增加了 `next_frame_ms`。离线解析器和它的测试样例都只读到按下耗时。原有 8 项 Python 测试全部通过，Windows 新采集的日志却在第一种布局就被拒绝。同一解析器还会接受截断的成功结果行和无效的编辑器开窗时间。

## 修复与验证

[日志读取器](../../tools/silent_measurements.py)检查单项测试的完整结果，逐处核对测试名，要求 6 种布局各有 3 项耗时。对[虚拟时钟](../../ui/src/plugin_launch/tests/timing.rs)，按启动、开窗和取得测量结果的先后关系核验，不固定具体延时。

在 Windows 上重新采集了支持的全部 6 项测试，日志均已通过校验，其中包含 18 项混音台计时。[离线测试](../../tools/test_silent_baseline.py)确认字段缺失、名称不符、结果截断和虚拟时序矛盾都会被拒绝。每当生成日志的测试有改动，都应使用实际测试输出复核。这些测试没有测量原生编辑器交互和画面上屏时间。

相关修复包括[识别重复采集的基准数据](0d0cf561-2217-44ab-9cff-b0f7c07b277c-duplicate-benchmark-rounds.zh.md)和[混音台布局调整](b0aa9e54-0fe5-4bf0-a1d5-ac19ca047c19-adaptive-mixer-layout.zh.md)。
