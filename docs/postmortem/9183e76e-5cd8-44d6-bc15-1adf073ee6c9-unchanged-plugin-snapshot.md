# Saving unchanged plug-in state misses a damaged snapshot

English | [中文](9183e76e-5cd8-44d6-bc15-1adf073ee6c9-unchanged-plugin-snapshot.zh.md)

## Symptom and cause

With an unchanged live sound, corrupt the saved component without changing its length, or remove the controller data. Manual save reported success in the first case. Closing an editor with automatic saving enabled dismissed it in the second. Both paths checked the project text but skipped the resource checks that run when the reference changes.

## Correction

Before reporting an unchanged save, [check the existing snapshot](../../engine/src/session/plugin_history.rs) and recheck the project text. The [automatic check](../../engine/src/session/plugin_host.rs) also takes this path when the worker reports no change. The [resource store](../../engine/src/plugin_state/resources.rs) checks length and digest. An error keeps the healthy group available and leaves the damaged file untouched. Retry after restoring the original data.

## Verification and limits

Both cases reproduced on Windows x64 with a silent worker. Both regression tests passed after the fix. The [manual save test](../../engine/src/session/plugin_host/state_tests.rs) checks redo after repair. The [close test](../../engine/src/session/plugin_host/auto_save_tests.rs) checks the error, open editor and consent before a successful retry. These tests use temporary files. They do not cover a file changing after verification.

Related case · [Confirming a capture after the project write](d9363b62-98b7-4234-995e-423366eb4a5d-plugin-capture-publication.md)
