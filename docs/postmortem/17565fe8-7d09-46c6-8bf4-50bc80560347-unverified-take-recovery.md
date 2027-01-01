# A failed save recommended an unverified recording

English | [中文](17565fe8-7d09-46c6-8bf4-50bc80560347-unverified-take-recovery.zh.md)

## Symptom and cause

A same-length edit after finalization caused publication to reject the take. The error still told the user to recover the changed file. The [save path](../../engine/src/session/audio_recording.rs) attached the same advice to every publication error, even when the failure was a digest mismatch.

## Correction

Retain the original handle through publication. On failure, check that the name still identifies the same regular file. Read up to the media limit and verify that the length stays stable and the SHA-256 digest matches the one recorded at finalization. Check the name again. Preserve the original error code. Only verified files receive a recovery suggestion. Report uncertain files as unverified. [Cleanup after a late rename](34bda28c-02c5-4568-a055-573c12890903-recording-cleanup-replacement.md) requires a separate identity check.

## Verification and limits

The [marker tests](../../engine/src/session/audio_recording/package_tests.rs) `equal_length_edits_after_verification_cannot_enter_the_package` and `publication_errors_never_recommend_missing_replaced_or_damaged_files` passed on macOS arm64. They covered equal-length changes, truncation, oversize, disappearance and replacement with identical bytes. An intact file still received recovery advice. The check cannot prevent later edits or guarantee recovery after a crash between payload and header writes.
