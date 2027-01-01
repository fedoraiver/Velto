# Copies of one benchmark count as independent rounds

English | [中文](0d0cf561-2217-44ab-9cff-b0f7c07b277c-duplicate-benchmark-rounds.zh.md)

## Symptoms and cause

Using the [sample report](../performance-sample.json) and a reformatted copy as separate rounds doubled the sample count across all 11 cases. Checking file identity caught repeated paths and hard links, but a copy acquired a new file identity. Repeated observations can distort the median and p95.

## Fix and verification

For [engine](../../tools/benchmark.py) and [GUI](../../tools/gui_benchmark.py) timing JSON, the [collector](../../tools/silent_baseline.py) also checks the source, `run.utc` and a digest of the raw timing arrays keyed by case. Formatting, field order and saved summaries do not affect that check. The sample and its copy now fail collection. [Regression tests](../../tools/test_silent_baseline.py) cover both producers.

This check cannot prove independence. A changed timestamp can conceal a copy. Separate [test logs](c992ee30-d725-4ca3-8758-bd100498476f-silent-log-format.md) have no capture timestamp and a virtual clock may repeat exactly. Preserve original inputs and collect each round independently.
