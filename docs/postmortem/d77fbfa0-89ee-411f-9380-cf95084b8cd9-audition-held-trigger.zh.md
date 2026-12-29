# 按住试听时切换上下文可能释放错音

[English](d77fbfa0-89ee-411f-9380-cf95084b8cd9-audition-held-trigger.md) | 中文

## 症状与复现

按住琴键后滑过另一键，再切轨或让窗口失焦。记录模拟音符事件的原目标、触发 ID 和连接代次。

## 原因与修复

按当前选区构造释放消息可能指向另一实例。换音前先释放原触发，并在上下文失效时清理。录制排除试听来源。固定琴键试听力度是用户要求，横向位置只参与琴键命中。

## 验证与边界

`piano_slide_releases_each_trigger_before_the_next_attack` 和 `piano_key_presses_have_constant_velocity_and_no_edit` 检查消息与编辑隔离。未测硬件 MIDI 或乐器发声。

核对位置 · [piano.rs](../../ui/src/keyboard/tests/piano.rs) · `5f3f9a4` · `3643f41`

相关案例 · [上一段录制的迟到状态会干扰新录制](6348ad7c-74b1-4db5-a886-54d5ce213f5a-late-take-status.zh.md)
