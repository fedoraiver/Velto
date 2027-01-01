# 保存失败时错误地建议恢复未经验证的录音

[English](17565fe8-7d09-46c6-8bf4-50bc80560347-unverified-take-recovery.md) | 中文

## 症状与根因

录音文件定稿后遭到等长改写，发布操作拒绝了这次录音，错误提示却仍建议用户恢复已变更的文件。[保存逻辑](../../engine/src/session/audio_recording.rs)给所有发布错误都附上了相同的恢复建议，即使失败原因就是摘要不符。

## 修正

发布期间保留原文件句柄。发布失败时，先检查文件名是否仍指向原来的普通文件。读取量不得超过媒体大小上限。确认文件长度保持稳定，且 SHA-256 摘要与定稿时的记录一致，再次检查文件名。保留原错误码。只有通过验证的文件才提示可恢复，无法确认的文件标为未经验证。[晚换名后的清理](34bda28c-02c5-4568-a055-573c12890903-recording-cleanup-replacement.zh.md)还需要独立检查文件身份。

## 验证与边界

[标记文件测试](../../engine/src/session/audio_recording/package_tests.rs)中的 `equal_length_edits_after_verification_cannot_enter_the_package` 和 `publication_errors_never_recommend_missing_replaced_or_damaged_files` 在 macOS arm64 上通过。覆盖了等长改写、截断、超限、文件消失和用字节完全相同的文件替换原文件。文件完好时仍提示可恢复。检查无法阻止后续改写，也无法保证写入数据后、更新文件头前发生崩溃时仍可恢复。
