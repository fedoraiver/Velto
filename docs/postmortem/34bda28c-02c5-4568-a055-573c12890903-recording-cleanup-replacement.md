# Recording cleanup could delete a replacement file

English | [中文](34bda28c-02c5-4568-a055-573c12890903-recording-cleanup-replacement.zh.md)

## Symptom and cause

A late rename could put another file at the staging name after the identity check. Both explicit cleanup after a save and automatic deletion when the [writer](../../engine/src/session/audio_recording/writer.rs) was dropped still removed whatever occupied that name.

## Correction

Disable automatic path cleanup. Use [the same cleanup routine](../../engine/src/session/audio_recording/cleanup.rs) for save, discard and writer teardown. Windows x64 reopens the original handle with delete access, denies further delete sharing, rechecks the name and requests deletion by handle. macOS and Linux move the entry exclusively into a fresh private directory, then compare device, inode and link count with the open file before removal. A mismatch triggers a no-clobber restore. If the original name is occupied again, preserve both entries and report the isolated location. Never recursively remove that directory.

A cleanup failure leaves a successful save committed. An explicit discard still ends the take. See [Verifying a recovery suggestion](17565fe8-7d09-46c6-8bf4-50bc80560347-unverified-take-recovery.md) for the separate publication failure path.

## Verification and limits

On macOS arm64, `cleanup_removes_only_the_open_recording_after_a_late_rename` and `failed_restore_preserves_both_late_arrivals_without_recursive_cleanup` passed using empty temporary files and handle identity checks. The writer replacement test and [package save and discard tests](../../engine/src/session/audio_recording/package_tests.rs) also passed. Windows and Linux remain untested here. The Unix check assumes the private directory remains under the engine's control. It does not establish atomic compare-and-unlink against a concurrent writer inside that directory.
