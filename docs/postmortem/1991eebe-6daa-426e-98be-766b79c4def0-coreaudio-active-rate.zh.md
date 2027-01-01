# 支持的采样率与开流后生效的采样率可能不同

[English](1991eebe-6daa-426e-98be-766b79c4def0-coreaudio-active-rate.md) | 中文

实际采样率缺失时，仅凭支持范围就可能通过最后检查。初始化后在控制线程重新查询端点。开始回调前必须确认设备身份、实际采样率、完整格式和通道布局均匹配。

[`coreaudio.rs`](../../engine/src/audio/devices/coreaudio.rs)

`coreaudio_rate_switch_rechecks_identity_and_layout_before_start` 已通过，覆盖模拟开流后速率信息消失。未打开硬件音频流。
