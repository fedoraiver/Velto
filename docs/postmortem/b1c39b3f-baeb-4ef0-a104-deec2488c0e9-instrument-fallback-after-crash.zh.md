# 乐器宿主崩溃后回退到内置音色

[English](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.md) | 中文

## 症状与复现

工作进程停止响应时，当前块会静音。重建计划却可能移除乐器占位，改用默认合成器。

## 原因与修复

将故障组身份、类型和延迟与失效进程分开保存，释放共享映射和权限。故障记录有效时，乐器保持静音，效果器按记录的延迟传递干声。停止、替换、插槽或总线不匹配以及外部重载工程都可能清除记录。若路由超出延迟预算，补偿可归零，乐器仍保持静音。

## 验证与边界

`retired_instrument_preserves_silence_and_latency_without_a_live_mapping` 核对映射释放、静音轨、回退与补偿计划元数据。未生成采样。故障记录不能为新进程授权。

核对位置 · [tests.rs](../../engine/src/plugins/host/tests.rs) · `ad6fd81`

相关案例 · [桌面信任策略变化后插件操作仍重复确认](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.zh.md) · [收起检查器后无法得知宿主故障](3c22084d-8299-4287-9946-d58bb4def2d0-missed-worker-failure.zh.md) · [素材已准备但片段仍需要缺失的处理能力](34823e9f-d5ea-4637-b4f3-76e0aff74366-unsupported-clip-processing.zh.md)
