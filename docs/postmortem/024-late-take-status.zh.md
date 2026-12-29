# 024 · 上一段录制的迟到状态会干扰新录制

[English](024-late-take-status.md) | 中文

## 症状与复现

取消后立即重新开始，把旧请求的录制 ID放到最后返回。核对请求时间戳和连接代次。

## 原因与修复

状态回复只描述发出请求时的那段录制。忽略早于当前开始时间入队的回复，连接变化时使待处理输入失效。跟随播放时由引擎负责时间戳。

## 验证与边界

`clock_metadata_follow_requests_omit_client_timestamps_and_show_status` 覆盖模拟请求和迟到状态。确认新录制仍在活动。不能据此推断录音延迟或真实设备时钟。

核对位置 · [recording.rs](../../ui/src/keyboard/recording.rs) · `1a8892c`

相关案例 · [023](023-audition-held-trigger.zh.md)
