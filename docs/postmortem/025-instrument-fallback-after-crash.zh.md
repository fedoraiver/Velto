# 025 · 乐器宿主崩溃后回退到内置音色

[English](025-instrument-fallback-after-crash.md) | 中文

## 症状与复现

工作进程失效时当前块会静音，重建计划却可能丢掉乐器占位并选中默认合成器。

## 原因与修复

将故障组身份、类型和延迟与失效进程分开保存，释放共享映射和权限。故障记录有效时，乐器保持静音，效果器按记录的延迟传递干声。停止、替换、插槽或总线不匹配以及外部重载工程都可能清除记录。若路由超出延迟预算，补偿可归零，乐器仍保持静音。

## 验证与边界

`retired_instrument_preserves_silence_and_latency_without_a_live_mapping` 核对映射释放、静音轨、回退与补偿计划元数据。未生成采样。故障记录不能为新进程授权。

核对位置 · [tests.rs](../../engine/src/plugins/host/tests.rs) · `ad6fd81`

相关案例 · [027](027-desktop-plugin-confirmations.zh.md) · [032](032-missed-worker-failure.zh.md) · [035](035-unsupported-clip-processing.zh.md)
