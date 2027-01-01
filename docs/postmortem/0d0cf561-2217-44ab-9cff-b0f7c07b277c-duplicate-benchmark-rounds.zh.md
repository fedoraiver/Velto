# 同一份基准报告的副本被计为多轮采样

[English](0d0cf561-2217-44ab-9cff-b0f7c07b277c-duplicate-benchmark-rounds.md) | 中文

## 现象与原因

把[示例报告](../performance-sample.json)和重新排版的副本作为两轮输入后，全部 11 个用例的样本数都翻了一倍。检查文件身份能发现重复路径和硬链接，但副本有新的文件身份。重复样本可能扭曲中位数和 p95。

## 修复与验证

对[引擎](../../tools/benchmark.py)和[图形界面](../../tools/gui_benchmark.py)的计时 JSON，[采集工具](../../tools/silent_baseline.py)还会核对来源、`run.utc` 和按用例名组织的原始计时数组摘要。排版、字段顺序和已保存的统计值不影响检查。现在一同传入示例及其副本时，采集会失败。[回归测试](../../tools/test_silent_baseline.py)覆盖两种来源。

这项检查无法证明各轮独立。修改时间戳可能掩盖复制行为。单独的[测试日志](c992ee30-d725-4ca3-8758-bd100498476f-silent-log-format.zh.md)不含采集时间戳，虚拟时钟的结果也可能完全一致。请保留原始输入，每轮独立采集。
