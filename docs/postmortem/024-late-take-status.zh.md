# 024 · 上一段录制的迟到状态会干扰新录制

[English](024-late-take-status.md) | 中文

## 症状与复现

复现时在同一连接上取消录制，立即开始下一段。在新录制收到 ID 前送达旧的状态回复。

## 原因与修复

迟到的活动回复可能绑定错误的 ID，迟到的非活动回复则可能清掉新录制。按原请求的入队时间判断，丢弃早于新录制开始的请求所对应的回复。连接变化时使待处理输入失效。跟随播放时由引擎负责时间戳。

## 验证与边界

`clock_metadata_follow_requests_omit_client_timestamps_and_show_status` 在第 17 段收到 ID 前注入第 10 段的旧回复 `active: true`。当前回复到达前 ID 保持为空。用例没有执行完整的取消和重启流程，也未验证真实设备时序。

核对位置 · [recording.rs](../../ui/src/keyboard/recording.rs) · `1a8892c`

相关案例 · [023](023-audition-held-trigger.zh.md)
