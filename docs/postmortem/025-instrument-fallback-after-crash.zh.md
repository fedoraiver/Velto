# 025 · 乐器宿主崩溃后回退到内置音色

[English](025-instrument-fallback-after-crash.md) | 中文

## 症状与复现

工作进程失效时当前块会静音，重建计划却可能丢掉乐器占位并选中默认合成器。

## 原因与修复

将故障组身份、类型和延迟与失效进程分开保存，释放共享映射和权限。保留乐器静音或已对齐的效果器干声，直到停止该组或主动重启。

## 验证与边界

`retired_instrument_preserves_silence_and_latency_without_a_live_mapping` 核对映射释放、静音轨、回退与补偿计划元数据。未生成采样。故障记录不能为新进程授权。

核对位置 · [tests.rs](../../engine/src/plugins/host/tests.rs) · `ad6fd81`

相关案例 · [027](027-desktop-plugin-confirmations.zh.md) · [032](032-missed-worker-failure.zh.md)
